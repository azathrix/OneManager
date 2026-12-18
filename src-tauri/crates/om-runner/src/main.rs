// 独立调试入口：从 stdin 读取 protocol 2 请求，向 stdout 输出进度、事件与结果。
fn main() {
    std::process::exit(om_engine::runner::serve_stdio());
}
