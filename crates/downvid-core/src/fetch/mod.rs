//! 直链分块下载与续传。
//!
//! 对应 `app/internal/fetch`（`direct.go` + `direct_state.go`）。
//! 解析器给出抖音/快手 CDN 直链时走这条路径，不经过 yt-dlp：
//! 直链有效期只有几分钟，二次提取既慢又可能拿到别的签名或清晰度。
//!
//! 这里保留 Go 版的两条核心约束：
//!
//! 1. **分段与续传判定必须逐字一致**（[`direct_state`]）。判宽了会把两个不同
//!    文件的片段拼成损坏视频，判严了会让暂停后的进度作废。
//! 2. **可取消**。用户暂停时保留 `.part` 与检查点，恢复时只请求未写入的区间。
//!
//! 模块拆成两个文件：规则（`direct_state`）是纯函数，下载器（`direct`）负责
//! 发请求、写文件、报进度。

mod direct;
mod direct_state;

pub use direct::*;
pub use direct_state::*;
