//! 分段规划与续传判据。
//!
//! 对应 `app/internal/fetch/direct_state.go`。这些规则守护的是「暂停后能不能
//! 接着下」：判断错一次，用户就丢一次进度；判断错得宽松，会把两个不同文件的
//! 片段拼起来，产出损坏的视频（比丢进度更糟）。

use serde::{Deserialize, Serialize};

/// 分段的最小粒度（1 MiB）。
pub const UNIT: i64 = 1024 * 1024;

/// 分段的硬上限。
///
/// 检查点会被写进 `.part.json` 并在恢复时读回，段数失控会让文件大得离谱；
/// 同时 [`can_resume_direct`] 用它拒绝明显损坏的数据。
pub const MAX_SEGMENTS: usize = 4096;

/// 标识「这份数据的来源」。
///
/// 四个字段缺一不可：URL 相同但 etag/Last-Modified 变了说明远端内容已换，
/// 此时拼接旧片段会得到损坏文件；total 变了同理。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub etag: String,
    #[serde(default)]
    pub last_modified: String,
}

/// 一个下载分段。
///
/// Start/End 是**请求区间**（End 不含，即 HTTP Range 的 end = End-1）；
/// Offset 是**已写入的字节数**（从 Start 起算的绝对位置）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Segment {
    pub start: i64,
    pub end: i64,
    pub offset: i64,
}

/// 落盘的续传检查点。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    #[serde(flatten)]
    pub resource: Resource,
    #[serde(default)]
    pub segments: Vec<Segment>,
}

/// 按总大小规划分段。
///
/// 多个小块由固定数量的工作连接领取，**快连接不必等待慢连接的大段**——
/// 这是「分块队列」相对「四段均分」的核心改进：后者里最慢的那一段决定总耗时。
pub fn create_direct_segments(total: i64, connections: i64) -> Vec<Segment> {
    if total <= 0 {
        return Vec::new();
    }
    let connections = if connections <= 0 { 8 } else { connections };
    let size = if connections <= 1 {
        total
    } else {
        // 目标段数 = connections * 8（每连接约 8 个块，便于负载均衡），
        // 但不超过 MAX_SEGMENTS；每段至少 UNIT（太小会让请求开销超过收益）。
        let target = connections.saturating_mul(8).min(MAX_SEGMENTS as i64);
        let divisor = target * UNIT;
        let blocks = (total - 1) / divisor + 1;
        (blocks * UNIT).max(UNIT)
    };
    let count = ((total - 1) / size + 1) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let start = i as i64 * size;
        let end = (start + size).min(total);
        out.push(Segment {
            start,
            end,
            offset: start,
        });
    }
    out
}

/// 对应 TS 的 `Number.isSafeInteger`：检查点来自磁盘，可能是手改过或旧版本
/// 写的，必须防住超出 JS 安全整数范围的数据——超过 2^53 的值在 JS 侧解析时
/// 已经失真，两侧对同一份数据的理解会不同。
fn is_safe_int(value: i64) -> bool {
    const MAX_SAFE: i64 = (1 << 53) - 1;
    (-MAX_SAFE..=MAX_SAFE).contains(&value)
}

/// 判断检查点是否可以续传。
///
/// 只接受**同一资源**的逐段检查点：文件预分配（比如先 truncate 到总长度）不能
/// 证明下载进度，把预分配文件当成已完成会让用户得到一个全是零字节的「下载完成」。
pub fn can_resume_direct(
    saved: &Checkpoint,
    resource: &Resource,
    file_size: i64,
) -> Option<Checkpoint> {
    if saved.resource != *resource || file_size != resource.total {
        return None;
    }
    if saved.segments.is_empty() || saved.segments.len() > MAX_SEGMENTS {
        return None;
    }

    for (i, seg) in saved.segments.iter().enumerate() {
        // 段必须首尾相接、从 0 开始、到最后一段恰好覆盖 total
        let want_start = if i == 0 { 0 } else { saved.segments[i - 1].end };
        if seg.start != want_start {
            return None;
        }
        if !is_safe_int(seg.start) || !is_safe_int(seg.end) {
            return None;
        }
        if seg.end <= seg.start || seg.end > resource.total {
            return None;
        }
        if i == saved.segments.len() - 1 && seg.end != resource.total {
            return None;
        }
        // offset 必须落在本段内：小于 start 说明写到了别处，大于 end 说明越界
        if !is_safe_int(seg.offset) || seg.offset < seg.start || seg.offset > seg.end {
            return None;
        }
    }
    Some(saved.clone())
}

/// 校验 206 响应的 Content-Range 是否与请求一致。
///
/// 不一致说明服务器返回了别的东西（换了个文件、忽略了 Range、代理改写了响应），
/// 这时候把数据写进分段会静默产出损坏的文件。
pub fn matches_direct_range(header: &str, start: i64, end: i64, total: i64) -> bool {
    // HTTP 的 end 是**闭区间**，而本模块的 End 是开区间，所以减 1。
    let want = format!("bytes {}-{}/{}", start, end - 1, total);
    header == want
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_resource() -> Resource {
        Resource {
            url: "https://cdn.example/video".to_string(),
            total: 8 * UNIT + 1,
            etag: "\"v1\"".to_string(),
            last_modified: String::new(),
        }
    }

    fn test_checkpoint() -> Checkpoint {
        let resource = test_resource();
        Checkpoint {
            segments: create_direct_segments(resource.total, 8),
            resource,
        }
    }

    #[test]
    fn segments_cover_whole_file() {
        let resource = test_resource();
        let segs = create_direct_segments(resource.total, 8);

        // 总大小 8MiB+1，块大小 1MiB → 9 段
        assert_eq!(segs.len(), 9, "8MiB+1 按 1MiB 切");
        assert_eq!(segs[0].start, 0);
        assert_eq!(segs[segs.len() - 1].end, resource.total);
        // 段必须首尾相接，不能有空洞也不能重叠
        for i in 1..segs.len() {
            assert_eq!(segs[i].start, segs[i - 1].end, "第 {i} 段与上一段不连续");
        }
    }

    #[test]
    fn small_file_uses_one_segment() {
        let got = create_direct_segments(1024, 8);
        assert_eq!(
            got,
            vec![Segment {
                start: 0,
                end: 1024,
                offset: 0
            }]
        );
        assert_eq!(create_direct_segments(test_resource().total, 1).len(), 1);
        // 非正数连接数回退到 8
        assert_eq!(create_direct_segments(test_resource().total, 0).len(), 9);
        // 空文件没有分段
        assert!(create_direct_segments(0, 8).is_empty());
    }

    #[test]
    fn only_accepts_written_offsets() {
        let mut saved = test_checkpoint();
        saved.segments[0].offset = 16384;
        let resource = test_resource();
        assert!(can_resume_direct(&saved, &resource, resource.total).is_some());

        // 文件大小与资源总大小不符：说明磁盘上是个预分配或残缺文件
        assert!(can_resume_direct(&saved, &resource, 16384).is_none());
    }

    #[test]
    fn rejects_changed_resource() {
        let saved = test_checkpoint();
        let assert_rejected = |name: &str, mutate: fn(&mut Resource)| {
            let mut changed = test_resource();
            mutate(&mut changed);
            assert!(
                can_resume_direct(&saved, &changed, test_resource().total).is_none(),
                "资源 {name} 变化后不该接受旧片段拼接"
            );
        };
        assert_rejected("url", |resource| resource.url = "changed".to_string());
        assert_rejected("total", |resource| resource.total += 1);
        assert_rejected("etag", |resource| resource.etag = "changed".to_string());
        assert_rejected("lastModified", |resource| {
            resource.last_modified = "changed".to_string()
        });
    }

    #[test]
    fn rejects_corrupt_checkpoint() {
        let resource = test_resource();
        let mut empty = test_checkpoint();
        empty.segments.clear();
        assert!(can_resume_direct(&empty, &resource, resource.total).is_none());

        for offset in [-1, resource.total + 1] {
            let mut saved = test_checkpoint();
            saved.segments[0].offset = offset;
            assert!(
                can_resume_direct(&saved, &resource, resource.total).is_none(),
                "offset={offset} 越界时应拒绝"
            );
        }

        // offset=0 是首段的合法初始值
        let saved = test_checkpoint();
        assert!(can_resume_direct(&saved, &resource, resource.total).is_some());

        // 段之间出现空洞
        let mut saved = test_checkpoint();
        saved.segments[1].start += 1;
        assert!(can_resume_direct(&saved, &resource, resource.total).is_none());
    }

    #[test]
    fn rejects_layout_errors() {
        let resource = test_resource();
        let mut saved = test_checkpoint();
        let last = saved.segments.len() - 1;
        saved.segments[last].end -= 1;
        assert!(
            can_resume_direct(&saved, &resource, resource.total).is_none(),
            "末段没覆盖到 total 时应拒绝"
        );

        // 超过段数上限
        let mut too_many = test_checkpoint();
        too_many.segments = (0..=MAX_SEGMENTS as i64)
            .map(|i| Segment {
                start: i,
                end: i + 1,
                offset: i,
            })
            .collect();
        let mut resource_huge = resource.clone();
        resource_huge.total = MAX_SEGMENTS as i64 + 1;
        assert!(can_resume_direct(&too_many, &resource_huge, resource_huge.total).is_none());
    }

    #[test]
    fn matches_direct_range_header() {
        assert!(matches_direct_range("bytes 100-199/1000", 100, 200, 1000));
        for bad in [
            "",
            "bytes 0-199/1000",
            "bytes 100-200/1000",
            "bytes 100-199/999",
        ] {
            assert!(
                !matches_direct_range(bad, 100, 200, 1000),
                "{bad:?} 不该通过"
            );
        }
    }
}
