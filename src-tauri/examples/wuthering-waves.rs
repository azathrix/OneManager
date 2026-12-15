#[path = "../src"]
mod support {
    // 两个独立入口共用窗口与视觉支持，每个入口只调用本游戏所需的接口。
    #[allow(dead_code, unused_imports)]
    pub mod game_window;
    #[allow(dead_code)]
    pub mod vision;
}
use support::{game_window, vision};

#[path = "../src/plugins/events.rs"]
mod scheduler;

#[path = "../src/plugins"]
mod plugins {
    mod descriptor;
    #[allow(dead_code)]
    mod desktop;
    mod protocol;
    mod wuthering;

    include!("../src/plugins/worker.rs");
    const ACTIVE: Plugin = wuthering::PLUGIN;
}

fn main() -> std::io::Result<()> {
    plugins::serve()
}
