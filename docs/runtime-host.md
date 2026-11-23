# 运行库与宿主边界

KatzeSystem2 提供 CatSystem2 2.6.1.90 的 Rust 运行库。宿主创建实例，提供输入、时间和服务，推进运行并消费输出。参考 art3m1s-core 的会话、资源提供者和绘制列表边界，沿用本项目已有脚本行为、资产格式和运行状态。

|边界|运行库|宿主|
|:--|:--|:--|
|资源与持久化|解析归档和脚本、解释资源名称、编解码存档，通过读取源及逻辑操作访问数据。|选择目录或其他存储，实现资源、配置、存档、导出和脚本文件服务；处理文件路径、枚举、权限及修改时间。|
|画面|合成场景、生成有序绘制命令、记录纹理来源和尺寸；保留脚本内部像素操作与截图语义。|执行绘制和窗口呈现，持有 GPU 资源；按脚本所需提供离屏回读。现有软件绘制可作为示例和测试后端。|
|声音与电影|解码、混音、控制循环与音量，提供 PCM 及电影帧；保留任务查询和完成时序。|选择音频设备、流格式和缓冲，拉取 PCM 并呈现电影；可选提供语音合成。|
|网络与系统|按脚本协议分发请求并管理任务状态。类型 62 的发帖请求默认以取消状态结束。|执行网络或系统动作，实施策略，回交结果；处理窗口、剪贴板、输入法、插件及对话框。|
|输入、字体和时钟|处理游戏输入和逻辑时钟，按字体数据完成字形度量与栅格化。|提供输入事件、运行时间和当地日期时间，发现字体并提供数据。|

其他语言宿主可通过[版本化 C ABI](c-abi.md)加载动态库。

Rust 宿主从 `katze_system2::session` 导入 `GameSetup`、`GameRuntime`、`FrameTime`、`FrameOutcome`、`StartupError` 和 `AdvanceError`。服务与对应的数据类型按下表从各职责模块导入。

|模块|宿主接口|
|:--|:--|
|`host::resources`|`ResourceServices`、`ResourceMode`、`ArchiveConfig`、`ArchiveEntry`、`Category` 及资源缓存|
|`host::storage`|`ReadSource`、`SharedSource`、`SourceReader`、`FolderPaths`、`ScriptSettings` 及脚本文件、存档、配置和导出服务|
|`host::graphics`|`DrawList`、`DrawCommand`、`FrameTexture`、`FrameCanvas`、`CanvasTileVersion`、`GraphicsBackend`、`SequenceCapture`、`Surface`|
|`host::audio`、`host::movie`、`host::media`|`Mixer`、`Pcm`、语音合成、电影解码及媒体执行方式|
|`host::model`|模型选择、播放实例、效果状态和带锚点偏移的透明图像帧|
|`host::input`、`host::font`|输入事件、按键绑定、`DeviceKeys`、`WheelButtons`、字体服务与参考栅格化实现|
|`host::platform`、`host::effect`|`WindowPreferences`、窗口与剪贴板请求、平台任务及外部效果播放器|
|`host::diagnostics`|脚本位置、调试消息、native 跟踪及 `QuizDebugSession`、`QuizDebugInput`|

模型宿主可用 `ModelPlayer::effects_active(system_time_ms)` 报告仍在播放的差分过渡或效果。运行时在提交待处理的模型参数后读取该状态，隐藏平面也会更新。即时应用参数的播放器可沿用默认的 `false`。 模型宿主可实现 `ModelPlayer::set_tone([red, green, blue])`，在合成模型图层时应用脚本给出的百分比。新实例默认 `[100; 3]`，色调变化在取帧前交给播放器。播放器返回 `false` 时，运行库调节返回帧的 RGB 并保留 Alpha。

未识别的 3D 粒子插件可由 `host::effect::EffectServices::open_particle` 接入。服务取得资源名和字节，为当前任务创建 `ParticlePlayer`。播放器通过借用的 `ParticleFrame` 更新运行库持有的网格，可在启动或更新时清除 `active` 来结束脚本等待。`ParticleContext::random` 提供与脚本共用的整数和浮点随机流。活动实例收到脚本停止命令时调用 `ParticlePlayer::stop`，之后仍可重启。运行库继续生成绘制命令，由图形宿主呈现。服务不可用时，装载返回插件诊断。

示例宿主可通过 `KATZE_PARTICLE_HOST` 指定独立的 32 位插件进程。配套控制台程序支持 2.0 至 2.2 的类型一插件。启动时接收插件文件路径，每个实例使用独立的输入输出流。宿主发送退出指令 `Q` 后关闭输入流并等待进程退出。可用 MinGW 编译该程序。

```sh
i686-w64-mingw32-gcc -O2 -municode examples/particle-host/main.c -o particle-host.exe
KATZE_PARTICLE_HOST="$PWD/particle-host.exe" cargo run --release --example runprobe -- "$GAME_DIR"
```

在其他平台可指定能启动该控制台程序并转换路径的启动器。此示例可从散装文件加载使用已接入回调的 2.1／2.2 类型一插件。两种版本都在启动和推进时使用会话的随机数，并调用控制台宿主的数值和向量函数。遇到未接入的回调时，进程返回诊断。

宿主可从 `host::graphics::software` 导入参考软件后端 `SoftwareBackend`，使用 `host::graphics::Surface` 保存输出。`runprobe` 用它执行离屏渲染。脚本工具可用 `graphics::RenderTarget` 的 `frame_canvas` 借出测试画布，或用 `draw_list` 向分块目标绘制。标准会话的呈现回调交付绘制列表，脚本截图与实时滤镜通过注册的后端取得回读。两种回读均要求宿主按请求返回指定尺寸。脚本截图、转场和实时滤镜保留宿主返回的 `Surface`。任务工具可通过 `Runtime::offscreen_surface()` 读取最近一次成功的脚本回读。MPEG 解码器从 `movie` 导入。绘制命令、`Surface` 和截图请求统一从 `host::graphics` 导入。任务树、原始命令编号、VM 缓冲区和分派表在底层 `runtime` 接口中供诊断和工具使用。

标准宿主用 `GameSetup::standard()` 创建根任务和清零后的脚本存储。需要指定容量时可用 `GameSetup::new(shared_slots, external_bytes)`，前者按 32 位值计数，后者按字节计数。启动前可将启动文档、游戏默认值及用户设置的 XML 字节交给 `configure_startup`，由它应用引擎与平台配置并返回游戏逻辑尺寸；配置无效时保留原有状态。绑定输入、资源和需要的其他服务，调用 `configure_canvas` 设置非零的逻辑输出尺寸并按游戏配置创建画布，再把启动配置中的脚本名称交给 `start_game(entry)`。该方法消费 `GameSetup`，并在创建任务前检查资源、输入和画布。成功后返回 `GameRuntime`，宿主可用它推进帧、呈现和拉取 PCM。宿主可先调用 `validate_startup` 检查这些条件；该检查不会访问宿主服务或装载脚本。两个方法使用 `session::StartupError` 分别报告缺少的服务；任务创建或入口装载失败由 `StartTasks` 携带原始诊断。

宿主可在启动前调用 `set_script_random_seed(u32)` 提供脚本随机种子。整数和浮点序列分别按该种子初始化。离屏示例可通过 `KATZE_SCRIPT_RANDOM_SEED` 传入同一个值，用于复现依赖随机抽取的分支。

逻辑尺寸取启动文档的 `SCREEN/width` 和 `SCREEN/height`。宿主通过 `window_preferences` 读取用户窗口尺寸、启动文档的全屏候选尺寸及当前全屏偏好，再根据设备能力决定实际模式。`configure_canvas` 同时设置呈现和输入使用的逻辑尺寸。桌面宿主按实际窗口尺寸换算鼠标坐标；离屏宿主的显式回放点击使用逻辑坐标，截图保持逻辑尺寸。

普通 KCS 的入口和后续装载使用已绑定的 `ResourceServices`。运行库按 `kcs` 类别补全名称，以 `ArchiveFirst` 模式读取字节并解析；补丁与归档顺序由资源服务决定。脚本工具从 `runtime` 导入 `TaskRuntime`。其中 `from_session` 接续已启动的会话，`from_setup` 接管启动步骤，`with_programs` 接收预解析程序，`with_resource_programs` 绑定现有外部存储。`TaskRuntime::start_game_with_tasks(entry)` 可另外取得用于诊断的任务编号。

宿主通过 `host::resources::ResourceServices` 提供资源，通过 `host::storage` 中的 `FileServices`、`SaveServices` 和 `ConfigurationServices` 分别接入脚本文件、存档和配置持久化。资源服务返回完整字节或可独立读取的 `SharedSource`；宿主可用 `CachedResources` 为自定义装载流程复用预读缓存。

标准会话在启动前必须通过 `set_input_device` 绑定 `host::input::InputDevice`。离屏宿主可提供只返回空闲状态的内存设备。`startup_input_bindings` 返回已经应用用户覆盖的八十个逻辑键槽，宿主可以用它构造 `DeviceKeys` 或自行维护输入状态。配置保存用 `InputDevice::key_configuration` 借用 `&[DeviceBinding; 80]`；使用 `DeviceKeys` 的宿主可返回 `Some(keys.bindings())`。返回 `None` 时使用启动配置。

`GameSetup::set_game_resources` 接受资源服务与声音配置文档。运行库按声音定义选定归档类别，应用用户覆盖以控制播放；宿主按该类别补全名称并提供读取源。没有新版声音定义时，使用启动文档里的旧版文件映射和声音组。自定义声音路由的宿主可以用 `set_resources`，由其资源服务直接处理 `sound` 类别。

调用 `advance(FrameTime { tick, increment, system_time_ms })` 推进一轮。`tick` 为游戏逻辑时钟（通常每秒 60 个单位），`increment` 是本轮传给任务的逻辑增量，`system_time_ms` 为可回绕的系统毫秒计数。先处理上一轮语言请求，再推进媒体和任务。语言刷新失败时保留失败项及后续请求，已成功应用的界面刷新在下一次成功推进时报告。

`GameRuntime::advance` 使用 `session::AdvanceError` 区分语言、电影、任务和配置通知错误，`diagnostic()` 返回原始诊断。`LanguageRefresh` 可在资源恢复后重新尝试，失败的调用尚未推进任务。`MovieUpdate` 在推进任务前停止出错的电影并返回原始诊断。下一次推进时脚本可用原句柄重播或释放电影。`ConfigurationNotification` 会在下一次完成语言和电影阶段后继续通知已推进轮次的剩余对象。`TaskUpdate` 可能已经改动状态，宿主应按诊断处理。任务工具的 `Runtime::advance` 和 `update` 仍返回原始 `Error`。

`FrameOutcome::Running { interface_language_refreshed }` 表示本轮成功。标志为真时，窗口宿主可以通过 `string_tables` 更新界面译文，再消费绘制和声音输出。`FrameOutcome::Exited` 表示根任务已退出，应结束会话循环；再次调用 `advance` 仍返回 `Exited`。需要自定义结构的调用方仍可用 `Runtime::new` 和 `update`。

窗口宿主在更新后调用 `process_window_requests(window)` 执行脚本提交的窗口请求。设备操作由 `WindowServices` 提供，运行库负责配置回写和任务通知。返回 true 表示应退出窗口循环；发生错误时可在后续调用继续处理尚未尝试的请求。

自行驱动窗口事件循环的宿主可分别用 `take_window_close_requests`、`take_window_requests` 和 `take_menu_item_requests` 取走关闭请求、窗口动作和菜单项更新。每个队列保留各自的提交顺序。关闭请求的 `notify` 为真时直接退出，为假时由宿主确认。处理 `CloseFromMenu` 时先调用 `prepare_menu_close`，再决定是否关闭。全屏切换成功后用 `report_fullscreen` 回报结果，任务通知通过 `notify_window_tasks` 提交，重建菜单时读取 `debug_mode`。同步宿主可继续用 `process_window_requests` 处理关闭和常规动作，再领取它保留的菜单和系统属性请求。

文本对话框通过 `text_entry_request` 取得初始文字及请求句柄，使用同一个句柄调用 `complete_text_entry` 确认或取消。以 `Arc::ptr_eq` 区分请求；同样的初始文字可以属于不同请求。过期请求返回 false。

宿主通过 `set_archive_config`、`set_folder_paths` 和 `set_script_settings` 提供脚本可查的路径及初始配置。图片导入宿主可用 `image_import_directory` 读取、用 `set_image_import_directory` 更新最后选择的 UTF-16 路径，供随后保存配置。标准会话的窗口和目录接口取代直接借用或替换原始设置；任务工具仍可从 `settings` 访问原始设置类型。启动配置和资源服务就绪后调用 `load_startup_language_tables` 装入初始译文；没有可用的界面语言前缀时，仅装入游戏表。

窗口宿主可通过 `set_window_content_rect` 和 `set_windowed_mode` 提供客户区绘图矩形和当前窗口模式。`take_clipboard_requests` 取走按序提交的剪贴板写入请求，保留发起任务和原始编码，由宿主解码并写入剪贴板。

宿主用 `GameRuntime::present_frame` 借用当前绘制列表和 `FrameCanvas`，无需创建软件渲染目标。通过 `texture` 解析命令中的纹理，通过 `tiles` 读取画布面块。缓存可为每个槽保留 `tile_version(index)` 返回的版本，版本改变后重新上传，返回 `None` 时释放槽中的纹理。像素写入和面块重建都会改变版本。各缓存独立比较自己的版本，调用 `acknowledge_upload` 不会清除版本。

`set_readback_backend` 设置脚本画面捕获与实时滤镜共用的离屏后端。实时模糊、马赛克和阴影在合成时同步回读中间结果，再把它们作为纹理交给最终绘制列表。`GraphicsBackend::render` 在透明背景上执行命令，返回与请求尺寸一致、从顶行开始紧密排列的 BGRA8 `Surface`。没有回读需求的会话可以不注册后端；脚本实际请求画面捕获或合成启用的实时滤镜时，缺少后端会报错。软件宿主可调用 `setup.set_readback_backend(SoftwareBackend)`，并用 `SoftwareBackend::render_into` 复用已有呈现目标。

全屏转场的活动状态随 `advance` 更新。宿主可跳过或重复取帧，脚本无需等待呈现便能收到转场完成状态。

需要连续截图时，回调同时收到一个 `SequenceCapture`。呈现提交后调用 `SequenceCapture::write_bgra` 交回从顶行开始的 BGRA 像素及以字节计的行距。软件宿主可用 `SoftwareBackend::submit_capture` 直接提交输出 `Surface`。每次请求只能提交一次；跳过呈现时可丢弃请求。运行库负责裁剪、编码 BMP 和编号，通过宿主文件服务写入。只需查看或离屏绘制时可用 `with_frame`。

离屏宿主在更新后用 `mix_audio_stereo(rate_hz, buffer)` 拉取 PCM；此调用可等待解码。设备宿主用 `connect_audio_output()` 取得可移交给音频线程的 `Mixer`，由回调用 `Mixer::render(rate_hz, buffer)` 拉取 PCM，无须借用运行实例。两者均覆写调用方缓冲，格式为左右交错、幅度 `[-1, 1]` 的 `f32` 采样。宿主可在两次调用间调整输出采样率，播放从当前采样位置继续。会话同时只允许一个 PCM 消费者。脚本先释放声音任务时，会话的内存混音和已交给宿主的混音器均继续输出静音。会话退出时由宿主停止回调并释放混音器。

替换设备时，宿主先停止回调并取回 `Mixer`，再把它传给 `disconnect_audio_output`。会话接回当前播放位置和待处理的控制，可直接在内存混音，或通过 `connect_audio_output` 连接新的混音器。 如果设备打开失败并丢弃了 `Mixer`，会话会在下次更新声音任务、混音或连接时接回状态。

宿主可通过 `host::audio::SpeechSynthesizer` 提供合成的 `Pcm`；字体服务及请求、编码和字形遮罩类型从 `host::font` 导入。遮罩每个像素提供一个 `0..=64` 的覆盖值，按从顶行开始的顺序排列。可复用 `host::font::Fonts` 处理宿主提供的字体，或实现自己的服务。软件图形后端、字形实现与混音器都可在无设备环境运行。

装载电影需要宿主先通过 `set_movie_decoder_factory` 注册 `host::movie::MovieDecoderFactory`。工厂打开 `SharedSource`，解码器返回 BGRA 帧与交错 PCM。更换工厂不影响已装载电影。默认库构建无需 C 工具链；启用 `builtin-mpeg` 并注册 `movie::MpegDecoderFactory` 可解码 MPEG-1 视频及 MP2／MP3 音轨。

角色模型由 `set_model_services` 注册的宿主负责。会话已绑定资源服务时，`ModelServices::open_with_resources` 同时接收 FES 模型选择的原始字节和会话的资源解析器，可沿用同一归档、补丁和散装资源查找规则。自行管理资源的宿主可实现 `ModelServices::open`。 宿主可用 `ModelSelection::parse` 和 `ModelSelection::open` 取得主体 PSZ 的读取源、初始动作名与选中动作行的差分表名称。选择中的后续选项仍保留原始字节。同一配置、主体和初始动作的选择由 `ModelPlayer::set_selection_options` 更新参数并延续播放。FES 传入启用过渡的标志，普通脚本传入调用值。回调返回 `false` 时会话重新打开播放器。`host::model::ModelConfig` 解析 `m2config` 类别中的主体及动作表，保留主体别名和空动作字段。主体资源可经 `m2psb` 类别解析，`decode_psz` 按宿主指定的解压字节上限提取 PSB 数据。 模型播放器可以用 `Surface::from_rgba` 将未压缩的 RGBA8 图集转换成与运行时一致的 BGRA8 表面。

FES 的 `m2body` 指令通过 `ModelPlayer::set_body_options` 交给当前播放器。每次更新在取帧前最多提交一组主体选项，多次修改时提交最后一组。模型选择更新后，运行库从 `ModelPlayer::default_body_options` 读取并缓存默认值，直到脚本显式覆盖。显式参数按 ASCII 大小写无关比较，省略参数会重发当前缓存值。宿主返回错误时保留待提交值。`m2enable_eff` 通过 `ModelPlayer::set_effects_mode` 提交模型平面的效果值。默认值为 `1`，显式设置会保留完整 DWORD，并在播放器替换后重新应用。

运行库按会话时钟向可见对象的播放实例请求透明 BGRA 帧，并把帧及锚点偏移交给合成器。偏移用平面变换前的逻辑像素表示。服务缺失或返回 `None` 时，脚本继续推进，模型平面无可见内容。删除平面或释放场景会释放播放实例。

示例宿主可通过 `KATZE_MODEL_HOST` 指定一个实现以下流协议的模型播放器。每个模型实例启动一个进程，使用标准输入和标准输出通信，诊断使用标准错误。全部整数使用小端序。字段为 `u32` 字节数和紧随其后的数据，空字段长度为零。

|消息|主程序发出|播放器回应|
|:--|:--|:--|
|打开|`KMOD` 加版本字节 `1`，随后依次发送 PSZ、初始动作名、表情差分表、主体差分表和选择选项五个字段。|`Y` 接受，`B` 同时支持主体差分，`E` 同时支持主体差分与效果值，`N` 表示不可用。`C` 后跟一个能力字节，`X` 后跟 `u16` 能力掩码。|
|载入过渡|`L` 加 `u32` 开关。需要能力 `0x40`。打开回应后先同步播放器支持的设置和视图，再发送过渡开关。更新选项前也按此顺序发送。零表示直接应用选中的差分。|`Y` 接受，`N` 返回错误。|
|参数更新|`O` 加一个选项字段。|`Y` 接受，`N` 请求重新打开。|
|主体默认值|`D`。需要能力 `0x10`。|一个主体差分键字段，使用脚本编码，最多 767 字节且不含 NUL。空字段表示没有默认差分键。|
|主体差分|`B` 加一个主体选项字段。需要能力 `0x01` 或打开回应 `B`／`E`。|`Y` 接受，`N` 返回错误。|
|模型效果|`E` 加 `u32` 效果值。需要能力 `0x02` 或打开回应 `E`。|`Y` 接受，`N` 返回错误。|
|色调|`T` 加三个 `u32`，依次为 R、G、B 百分比。需要能力 `0x04`。|`Y` 由播放器应用色调，`N` 由运行库处理。返回 `N` 后输出恢复为中性色调。|
|效果状态|`A` 加 `u32` 会话毫秒数。需要能力 `0x08`。|`Y` 表示效果仍在进行，`N` 表示没有进行中的效果。隐藏的平面也会查询。|
|模型设置|`S` 加 `u32` 条目数。每项依次为 `u32` 设置键、组名字段、`i32` 值。需要能力 `0x20`。|`Y` 替换会话的全部设置覆盖项，零条目恢复默认值。`N` 返回错误。|
|重建视图|`V` 加 `u32` 逻辑宽和高。需要能力 `0x20`。|`Y` 完成重建，`N` 返回错误。|
|动作控制|`G` 加 `u32` 操作。需要能力 `0x80`，零清理动作，一推进动作，二加一个动作名称字段并启动，三查询动作，四加 `u32` 属性编号并查询属性。|变更请求以 `Y` 接受并使前一帧失效，`N` 返回错误。动作查询时 `Y` 表示仍在进行，`N` 表示已结束。属性查询以 `Y` 后跟三个 `i32` 返回，`N` 表示缺失。|
|差分控制|`P` 加 `u32` 操作，需要能力 `0x100`。操作零发送 `u32` 模式和值字段。操作一查询当前键。操作二依次发送 `u32` 倍率类型（零表示速度，一表示数值）、`f32` 倍率、`u32` 标记（零表示全部参数，一表示后接参数名字段）。操作三结束当前效果。|操作零、二和三以 `Y` 接受并使前一帧失效，`N` 返回错误。操作一返回用逗号分隔的当前键字段，最多 2047 字节且不含 NUL。|
|语音口型|`U` 加 `u32` 播放状态、`u32` 值数量和相应数量的 `u32` 音量值。需要能力 `0x200`。状态一表示语音仍在播放，状态零表示结束或解绑，并且值数量为零。|`Y` 接受，`N` 返回错误。|
|独立口型轨道|`J` 加 `u32` 类型（单独轨道为一，电平表为二）、`u32` 语音开始时间和轨道数据字段。需要能力 `0x600`。|`Y` 接受，`N` 继续尝试其他数据或 PCM。接受后的结束通知仍使用 `U`。|
|模型功能开关|`Q` 加 `u32` 功能编号（四表示眨眼，五表示口型）和 `u32` 模式。需要能力 `0x800`。|`Y` 接受，`N` 返回错误。|
|待机动作|`W` 加 `u32` 标记。标记一后接采用脚本编码的动作名字段，标记零停止动作。需要能力 `0x1000`。|`Y` 接受，`N` 返回错误。|
|惯性组|`I` 加 `u32` 标记及 `u32` 模式。标记一后接采用脚本编码的组名字段，标记零恢复全部组的零模式。非零模式暂停该组惯性，模式变更清除其累积运动。需要能力 `0x2000`。|`Y` 接受，`N` 返回错误。|
|模型淡变|`H` 加 `u32` 毫秒时长，零表示直接应用。需要能力 `0x4000`。|`Y` 接受，`N` 返回错误。进行中的淡变通过 `A` 报告。|
|模型滤镜|`M` 加 `u32` 模式。一、二、三分别表示灰度、棕褐色和反色，其他值关闭滤镜。需要能力 `0x8000`。|`Y` 由播放器在合成图层前应用滤镜。`N` 提供无滤镜帧并由运行时处理。|
|取帧|`F` 加 `u32` 会话毫秒数。|`F` 加 `u32` 宽高、`i32` 锚点偏移 X/Y 以及紧密排列的 BGRA8 数据。`N` 隐藏并清空当前帧，`R` 继续使用上一份可见帧。|

接受 `S`、`V` 或处理 `T`、`M` 后，播放器须先返回新的 `F` 帧才能再次使用 `R`。`T` 的 `[100, 100, 100]` 表示恢复中性色调。

示例的模型设置在会话内共享。设置页可以在尚未打开模型时读写。示例默认启用动作、差分效果、惯性效果、眨眼和口型，默认关闭淡变和 `interleave`。各组的默认惯性级别为 100，默认启用惯性。设置键使用 `ModelSetting` 的编号，组名沿用脚本编码。支持 `0x20` 的播放器在打开时收到当前设置，后续变更和效果刷新会在下一次播放器操作前送达。效果刷新可以重新提交相同设置。每次提交都重新应用会话效果，并保留当前模型的覆盖值。`V` 仅在脚本请求重建后发送。

显式淡变在第一次应用请求时以会话毫秒数开始。`A` 查询最近一次模型更新留下的淡变状态，也可报告其他活动效果。`P` 的操作三结束当前效果，保留等待下一次更新的淡变请求。后续取帧和状态查询使用同一时钟，并处理 `u32` 时间回绕。原引擎的透明边缘及混合规则见[淡变验证](runtime-probes.md#模型淡变的时钟与像素)。

模型差分表的曲线由播放器解释。2.6.1.92 的 `#chain` 将 `fade` 解析为曲线 5。`#pattern_shift` 使用其自身的曲线列，未指定或无法识别的名称使用曲线 0，第四列的整数时长仍然有效。

示例通过同一资源服务展开差分表 `#include` 段，按 `m2config` 类别查找被引用的文件，并将内容按顺序交给播放器。每张表及其引用的读取总量限制为 4 MiB。缺失的引用、循环引用及超过深度限制的引用会返回诊断。单个 PSZ 限制为 128 MiB，返回帧限制为 64 MiB。播放器应刷新每条回应。释放模型时示例终止并回收对应进程。

离屏和桌面示例识别到 WebM 或 Matroska 时，使用 `PATH` 中的 `ffprobe` 和 `ffmpeg` 探测并解码，支持 VP8／Vorbis WebM。其他电影默认使用可选的内置 MPEG 解码。设置 `KATZE_FFMPEG_MOVIES=1` 可统一使用 FFmpeg。该方式要求媒体能够从不可寻址的输入管道解码。视频按报告的帧率输出，音轨输出同一时间基准下的立体声 PCM。 时长查询优先使用视频流时长，缺失时使用容器时长。播放继续到视频和音轨均结束。电影资源通过宿主提供的流读取，示例无需把电影解包到磁盘。运行库不需要外部媒体程序。

C 示例宿主在创建会话前可通过 `katze_game_set_movie_host` 接收媒体回调。Art3m1s 使用该接口接入包内 FFmpeg 媒体宿主以播放 WebM 和 Matroska。单独调试示例宿主时，可设置 `KATZE_FFMPEG_MOVIES=1` 使用 `PATH` 中的 `ffprobe` 和 `ffmpeg`。其他电影由构建中启用的 MPEG 解码器处理。

C 示例宿主也可在创建会话前通过 `katze_game_set_model_host` 接收模型回调表。宿主保持表可读到 `create` 返回，回调及其上下文须存活到 `destroy` 返回。

宿主在更新后可用 `take_script_messages` 取走调试文字。即使更新返回错误，已生成的消息仍可取出。`set_native_trace` 注册当前运行实例的可选回调，运行时分派 native 时发送开始和结束事件，带任务号、原始调用编号、VM 字节偏移及失败标记。调用可嵌套，计时和输出由宿主决定。两个示例使用 `KATZE_TRACE_SCRIPT` 显示脚本消息，使用 `KATZE_TRACE_TIMING` 记录慢调用。

宿主可通过 `script_positions` 只读枚举已登记脚本的当前位置，包括失败后仍登记的脚本。KCS 报告字节偏移；FES 报告块、块内指令索引和是否有待续处理的指令。失败位置以 `advance` 返回的错误为准。

`set_diagnostic_trace` 为当前实例启用指定类别的诊断，例如输入、任务消息及 FES。回调在推进过程中同步收到类别和借用的格式化参数；如需保留请在回调中转成自有字符串。诊断文字可随版本变化，按编号统计 native 调用应使用结构化的 `set_native_trace`。传入 `None` 关闭探针。示例可设置 `KATZE_TRACE_MOVIE` 查看独占电影句柄的装载、播放、停止及释放；时间字段使用宿主传入的 `system_time_ms`。

默认工作区包 `katze-system2` 发布为库。离屏宿主入口是 `cargo run --release --example runprobe -- "$GAME_DIR"`；需要 MPEG 解码时加入 `--features builtin-mpeg`，或使用上述 FFmpeg 模式。普通运行直接使用 `GameRuntime`，每轮消费内存 PCM 以推进播放时钟。可用 `KATZE_PROBE_SHOT` 输出终帧，并用 `KATZE_PROBE_AUDIO_STATS=1` 显示采样统计和完整 PCM 的校验值。 `KATZE_PROBE_SOUND=0,1` 记录指定物理声道的播放、音量变化和停止，`all` 记录所有声道。 `KATZE_PROBE_DETACHED_MIXER=1` 通过独立混音器的 `render_blocking` 等待解码并输出离屏 PCM。实时设备继续调用 `render` 消费已准备的采样。同一示例的自动回放和 VM 检查由辅助模块通过任务接口执行。 设置 `KATZE_PROBE_SHARED` 为 `起始槽:数量` 可在 `KATZE_PROBE_DUMP` 指定的轮次查看连续的共享数值槽。使用 `KATZE_PROBE_NATURAL_MOVIES=1` 时，自动点击和 Ctrl 快进在独占电影装载后暂停，直到脚本释放电影。脚本检查工具和桌面宿主是单独的仓库内包，分别通过 `cargo run -p katze-script -- ...` 和 `cargo run -p katze-desktop --bin window_startup -- "$GAME_DIR"` 执行。桌面宿主默认启用 MPEG 解码，桌面输入的合成验证用 `cargo test -p katze-desktop --test window_host`。

`KATZE_PROBE_SCAN` 接受逗号分隔的 native 编号，扫描挂载归档与补丁中的 KCS。结果按归档标记调用位置，调用编号属于脚本使用的宿主表。将轮数设为 `0` 可省略逐帧回放。

示例默认使用 CP932 解释脚本和姓名表，可显式设置 `KATZE_SCRIPT_ENCODING=cp932`。使用其他编码的汉化补丁时应设置 `KATZE_SCRIPT_ENCODING`，例如 GBK 补丁使用 `KATZE_SCRIPT_ENCODING=gbk`。其他宿主通过 `ResourceServices::script_encoding` 提供该设置。

标准会话默认在调用线程解码。Vorbis 装载时准备完整 PCM，每个来源受 64 MiB 的 PCM 容量上限约束。电影随会话推进增量解码，内存混音在需要更多样本时也可以推进解码。设备回调只取已准备的 PCM。宿主可在启动前用 `set_media_decode_mode(DecodeMode::Threaded)` 开启后台电影解码和 Vorbis 预取。两个示例宿主均启用此模式。裸 WebAssembly 目标始终在调用线程解码。`ReadSource::read_at` 可能在后台调用，读取源须支持独立偏移与并发读取。

文件导出服务在会话线程选择目的地。`ExportServices::start` 默认同步执行 `ExportWork`。宿主也可以自行安排工作并返回 `ExportJob`，由会话轮询完成状态。完成通知在会话线程回调。导出任务删除后，排队工作会跳过，活跃工作会在分段读取或写入操作之间检查取消状态。宿主可释放作业句柄，让已经进到宿主的 I/O 自行结束。
