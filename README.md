# KatzeSystem2

CatSystem2 2.6.1.90 的可嵌入运行库，提供 Rust 接口与版本化 C ABI。宿主提供资源、输入和设备服务；仓库另提供离屏运行示例及脚本检查工具。

需要 Rust 1.87 或更新版本。默认库构建无需 C 编译器；宿主按游戏需要接入电影解码器。下方离屏示例选择了可选的 MPEG 解码功能，该功能需要 C 编译器。

```sh
cargo test --locked --all-features
cargo build --locked --release -p katze-system2-ffi
cargo run --locked --release --features builtin-mpeg --example runprobe -- "$GAME_DIR"
cargo run --locked -p katze-script -- eval 2048 '1+2*3'
cargo run --locked -p katze-script -- inspect demo.cst
cargo run --locked -p katze-script -- native-calls ordinary scripts/
```

`inspect` 接受一个或多个文件，也可检查目录中的文件；输出读取数量与结构诊断数量。

`native-calls` 按指定宿主表批量统计 KCS 调用编号、参数字节数和调用点数量。

桌面宿主单独构建：`cargo run --locked --release -p katze-desktop --bin window_startup -- "$GAME_DIR"`。

示例也可设置 `KATZE_FFMPEG_MOVIES=1`，用 `PATH` 上的 `ffmpeg` 和 `ffprobe` 播放 WebM 等格式；此时 `runprobe` 无需启用 `builtin-mpeg`。

[嵌入运行库](docs/runtime-host.md) · [C ABI](docs/c-abi.md) · [脚本参考](docs/README.md) · [接口使用与实现范围](docs/api.md) · [阶段进展](GOAL.md) · [依赖许可证](THIRD_PARTY.md)

项目采用 [LGPL-2.1](LICENSE)。
