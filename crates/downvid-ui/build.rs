fn main() {
    // 界面文件与 Rust 代码一起编译：写错属性名会在编译期报错，
    // 而不是运行时只渲染出空白（Slint 的属性拼错不会警告）。
    slint_build::compile("ui/app.slint").expect("编译 ui/app.slint 失败");
}
