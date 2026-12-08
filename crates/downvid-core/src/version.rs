//! 版本号比较。
//!
//! 这是 [`app/internal/update/sources.go`](../../../app/internal/update/sources.go)
//! 的 `CompareVersions` 的逐字移植：剥离开头的 `v` / `V`，按 `.` 与 `-` 切段，
//! 每段转成整数（非数字段按 0 处理），逐段比较，缺的段按 0 补。
//!
//! # 为什么照抄一个「不完整」的实现
//!
//! 迁移期间两套实现要能对同一输入给出同一答案，否则会出现「Go 说有更新、
//! Rust 说没有」。语义上的改进（真正的 SemVer 预发布序）要等切换完成后再做，
//! 现在改动只会让对拍测试失去意义。
//!
//! 已知偏差（**不属于移植 bug**，是原实现的性质）：
//!
//! ```
//! # use downvid_core::version::compare;
//! // 1.16.0-beta.1 的段是 [1,16,0,0,1]，比 1.16.0 的 [1,16,0] 大 —— 预发布被当成更新。
//! assert!(compare("1.16.0-beta.1", "1.16.0").is_gt());
//! ```
//!
//! 做 beta 通道时必须先修掉这一点，见 `docs/dev/rust-migration.md`。

use std::cmp::Ordering;

/// 把版本号切成数字段。`-` 与 `.` 都是分隔符，非数字段按 0 计。
fn segments(value: &str) -> Vec<i64> {
    value
        .strip_prefix('v')
        .or_else(|| value.strip_prefix('V'))
        .unwrap_or(value)
        .split(['.', '-'])
        .map(|part| part.parse::<i64>().unwrap_or(0))
        .collect()
}

/// 逐段比较两个版本号。
///
/// 与 Go 版一致：段数不同时短的补 0，所以 `1.2` 与 `1.2.0` 相等。
pub fn compare(a: &str, b: &str) -> Ordering {
    let left = segments(a);
    let right = segments(b);
    let len = left.len().max(right.len());
    for index in 0..len {
        let x = left.get(index).copied().unwrap_or(0);
        let y = right.get(index).copied().unwrap_or(0);
        if x != y {
            return x.cmp(&y);
        }
    }
    Ordering::Equal
}

/// `candidate` 是否比 `current` 新。更新检查用的就是这个判断。
pub fn is_newer(candidate: &str, current: &str) -> bool {
    compare(candidate, current).is_gt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_prefix_and_compares_numerically() {
        assert_eq!(compare("v1.10.0", "1.9.9"), Ordering::Greater);
        // 字符串比较会把 "1.10" 排在 "1.9" 前面；这里必须按数字比。
        assert_eq!(compare("1.10", "1.9"), Ordering::Greater);
    }

    #[test]
    fn missing_segments_count_as_zero() {
        assert_eq!(compare("1.2", "1.2.0"), Ordering::Equal);
        assert_eq!(compare("1.2.0.0.0", "1.2"), Ordering::Equal);
    }

    #[test]
    fn non_numeric_segments_are_zero() {
        // 日期版本号（yt-dlp 风格）与语义版本号都可能出现非数字段
        assert_eq!(compare("2026.12.06", "2026.12.06"), Ordering::Equal);
        assert_eq!(compare("1.x.0", "1.0.0"), Ordering::Equal);
    }

    #[test]
    fn matches_go_for_equal_and_older() {
        assert_eq!(compare("1.14.1", "1.14.1"), Ordering::Equal);
        assert_eq!(compare("1.14.0", "1.14.1"), Ordering::Less);
    }

    #[test]
    fn prerelease_sorts_above_release_like_go() {
        // 钉住原实现的性质，避免迁移时「顺手修好」而对拍失败。
        // 做 beta 通道时这条会翻过来，届时两套实现要一起改。
        assert!(compare("1.16.0-beta.1", "1.16.0").is_gt());
    }

    #[test]
    fn is_newer_is_strict() {
        assert!(is_newer("1.14.1", "1.14.0"));
        assert!(!is_newer("1.14.0", "1.14.0"));
    }
}
