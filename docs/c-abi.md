# C ABI 宿主

用 `cargo build --locked --release -p katze-system2-ffi` 构建动态库。宿主使用随库提供的 `katze_system2.h` 声明接口，链接或动态查找 `katze_system2_get_api`。查询时传入 `KATZE_ABI_VERSION`、`sizeof(KatzeApi)` 和表指针的地址。版本或大小不匹配时返回 `KATZE_E_VERSION`，并清空输出指针。表由库持有，在卸载前一直有效。所有带 `struct_size` 的输入结构都应填入当前声明的 `sizeof`。

首发前只有一个开发 ABI `0`，新增函数和布局改动直接更新这张表及其配套结构。宿主必须使用与动态库配套的头文件重新编译，即使结构体大小相同。ABI 兼容性从首个正式发布起维护，以该版本的公开布局为基线。

1. 实现 `KatzeHost` 中的资源打开、按偏移读取和关闭回调。回调按资源类别和请求的查找模式选择归档、补丁或散装文件。每次打开提供一份稳定的内容快照，在收到关闭回调后释放。需要存档或配置持久化时，提供 `store` 并处理对应的操作。
2. 填写 `KatzeCreateInfo`，提供带 XML 声明的 UTF-8 启动文档、入口名、游戏需要的配置和字体数据。`create` 同步启动会话。对汉化脚本可提供 `script_encoding`，例如 `gbk`。调用 `session_info` 获取逻辑画面尺寸。
3. 提交时钟并调用 `step`，随后用 `present` 请求绘制。`render` 回调收到有序三角形与该批次的纹理。运行库请求截图、滤镜或转场时，宿主按回调要求写回 BGRA 像素。连续截图会在呈现回调中提供 BGRA 输出缓冲区，再通过宿主的文件回调写入 BMP。使用 `mix_stereo` 拉取交错的浮点 PCM，由宿主缓冲并交给音频设备。`step` 返回退出标记后，销毁会话。

资源打开和文件操作中的 `KATZE_NAME_BYTES` 表示原始路径字节。宿主可按资源命名规则和会话编码查找，私有字体名固定使用 CP932。`KATZE_NAME_UTF16` 使用本机字节序。运行库在同一编码中补全类别路径。两种路径的长度均按字节计，名称均无结束符。

提供 `KatzeHost.configure_input` 后，`create` 会在输入查询前交付 80 个逻辑键位，已应用 `user_settings_xml` 中的覆盖。`enabled` 标记可用槽位，`codes` 和 `repeat` 先按键盘、鼠标、手柄、触摸索引，再按组 0 到 3 索引。宿主在回调返回前复制所需配置，用它匹配设备事件，并在 `input` 的 `KATZE_INPUT_KEY` 查询中按逻辑键和组报告事件掩码。键盘、鼠标、手柄和触摸掩码分别为 1、2、4 和 16。未支持的输入操作可返回 `KATZE_ABSENT`，按缺省的前台、无输入或无设备动作处理。修改键位后，宿主更新自己的设备映射，再用 `set_input_bindings` 提交完整的 80 项供后续配置保存。调用返回后即可释放传入的表。配置文件保存键盘、鼠标和手柄绑定，触摸绑定由启动配置提供。

省略 `store` 时，会话仍通过 `open` 读取现有存档。写入、删除和时间查询按宿主返回 `KATZE_ABSENT` 处理，脚本获得相应的未完成结果。配置和文本日志的写入请求在此模式下完成而不落盘。

脚本需要展开目录变量时，在 `KatzeCreateInfo.folders` 提供 `KatzeFolderPaths`。`user_data` 对应 `%USERPROFILE%`，`common_data` 对应 `%ProgramData%` 和 `%ALLUSERSPROFILE%`。其余四项分别对应 `%brand%`、`%title%`、`%save%` 和 `%imglib%`。值按本机字节序以 UTF-16 单元传入，`len` 为单元数。`create` 返回后即可释放输入缓冲区。图像导出的展开路径通过 `store` 回调交给宿主。无需展开路径的脚本可以省略 `folders`。

每个会话使用自己的工作线程。宿主线程可并发调用函数表。同一会话的任务按接受顺序执行，不同会话独立推进。独立混音可与同一会话的任务并行。所有宿主回调都在所属会话线程执行。多个会话共用同一回调时，宿主须同步访问共享数据。宿主可以把帧复制给设备所在的线程。同步回读需要在回调返回前完成，转交回读时应让设备线程继续处理请求。回调不得重新进入会话函数，也不得等待依赖会话线程完成的工作。调用线程应先释放回调需要的锁。对于音频，在宿主的生产线程拉取 PCM，并通过宿主缓冲送入实时设备回调。

在 `KatzeCreateInfo.flags` 设置 `KATZE_CREATE_DETACHED_AUDIO` 可由宿主线程独立消费 PCM。此时 `mix_stereo` 在调用线程执行，可与 `step` 或 `present` 重叠。对同一会话的混音调用仍串行。宿主回调在会话线程执行。超出整段 PCM 容量的流式 Vorbis 由会话读入压缩数据，解码线程按需预取采样。独立混音读取已准备的采样，采样未就绪时输出静音。`flags` 为零时，混音与其他会话任务一同排队。

`destroy` 先使句柄失效，再等待已受理的工作结束，释放其资源并返回。宿主需要保持回调和上下文有效，直到 `destroy` 或失败的 `create` 返回。卸载动态库前，应等待全部宿主调用返回。失败状态的 UTF-8 诊断通过 `copy_last_error` 在原调用线程查询。绘制回调收到的数组及像素视图只在该次回调中有效。

在 `KatzeCreateInfo` 中可同时配置下列宿主服务。留空时使用运行库的默认行为。需要内置 MPEG 解码时可为绑定包启用 `builtin-mpeg`。

`KatzeCreateInfo.export_host` 接收脚本的归档导出。`select` 为任务选择宿主目的地并返回令牌，返回 `KATZE_ABSENT` 时结束任务而不打开归档。运行库解包后依次向宿主提交 UTF-8 相对目录和文件路径。宿主决定写入位置及覆盖策略。路径和数据仅在回调期间有效。导出在会话线程完成，释放目的地后可由 `finished` 接收结果。未配置该服务时脚本按取消处理。

提供 `KatzeMovieHost` 时，由宿主打开、推进、回绕及关闭解码实例。`open` 返回 `KATZE_ABSENT` 时，启用了内置 MPEG 的构建会尝试用内置解码器打开同一资源。打开时收到的读取描述符可复制，源在该实例的关闭回调返回后失效。宿主每次推进可提供一帧 BGRA 和一段立体声 PCM，返回的缓冲区需保持到同一解码实例的下一次回调。运行时把电影画面加入绘制列表，并把 PCM 混入同一会话的音频输出。

`KatzeParticleHost` 负责打开插件播放器、提交网格、停止和释放。粒子回调使用与脚本共用的随机流，运行时继续管理更新时钟和绘制命令。清除 `active` 可结束粒子效果和对应的脚本等待。回调返回后，网格数组及随机流描述符均失效。

提供 `KatzeModelHost` 时，普通 KCS 脚本可以通过 925 检测到模型支持。运行时解析模型选择，将主体读取接口、初始动作和展开引用的差分表交给宿主。宿主返回 BGRA 帧和相对于模型锚点的偏移，并报告差分效果是否仍在播放。 `frame` 同时收到会话毫秒和模型任务的已用逻辑刻度，任务暂停时逻辑刻度保持不变。可选的 `set_plane_position` 在每次取帧前收到平面在逻辑画面中的横纵位移。运行时将该帧纳入绘制列表，并根据效果状态推进脚本等待。模型主体读取描述符可以复制，在模型回调期间使用，直到 `close` 返回。其他输入视图仅在 `open` 中有效。`KatzeModelInput.transition` 为零时直接应用选中的差分，为一时按播放器的过渡规则应用。相同主体和初始动作的选择可以用 `set_options` 更新，回调收到同样的过渡开关。

可选的 `KatzeModelHost.default_body_options` 按当前模型选择返回脚本编码下的默认主体差分键，最多 767 字节且不含 NUL。运行时在模型选择更新后读取并缓存默认值，供无参数的 `m2body` 重发。脚本设置了不同的主体参数后，后续重发沿用脚本值。`KATZE_ABSENT` 或省略回调表示空默认值。

`get_setting` 和 `set_setting` 读取及修改整个会话的模型设置，键使用 `KATZE_MODEL_*` 常量。惯性级别和开关带有脚本编码的组名，其他设置的组名为空。`get_setting` 返回 `KATZE_OK` 时将有符号值送到脚本的局部数值槽，返回 `KATZE_ABSENT` 时保留该槽原值。`reset_settings` 恢复宿主配置的默认值。`reset_view` 使用会话逻辑宽高重建模型视图。这些回调均可省略，也可以返回 `KATZE_ABSENT` 跳过操作。

普通模型任务可通过 `clear_actions` 清理动作，或通过 `advance_action` 推进当前动作。`start_action` 使用脚本编码下的动作名。`action_active` 返回 `KATZE_OK` 表示仍在进行。以上回调均可省略，`KATZE_ABSENT` 表示跳过请求或动作已结束。`attribute` 可选回传三个有符号属性值。省略回调时，从表情差分表读取属性，并按模型视图配置缩放前两个值。原表无记录或回调返回 `KATZE_ABSENT` 时，脚本读取三个零。

`set_differences` 接收脚本编码下的差分选择和原始模式值。`current_differences` 返回当前选中的键，以逗号分隔，最多 2047 字节且不含 NUL。省略回调或返回 `KATZE_ABSENT` 时，更新请求直接完成，查询返回空字符串。

`set_difference_scale` 更新差分参数的播放速度或数值倍率。使用 `KATZE_MODEL_DIFFERENCE_SPEED` 或 `KATZE_MODEL_DIFFERENCE_VALUE` 指定倍率类型。参数名使用脚本编码，`parameter.data` 为 `NULL` 表示全部参数。脚本提交字典时，每条按键名顺序单独送达。普通模型任务和 FES 共用 `set_effects_mode`。`clear_effects` 结束正在播放的效果，保留已选差分键和下一次更新的淡变请求。

普通模型任务绑定语音后，`update_lip_sync` 在 `frame` 前收到当前播放位置开始的一组无符号音量值。`playing` 为零表示语音结束或解绑。值数组只在回调期间有效。播放器按模型自身的口型规则使用这些值。若提供 `start_lip_track`，运行时先尝试 LPB，再尝试 LV 或 DBT。接受后，`seek_lip_track` 可在取帧前接收对应声音通道的已用逻辑刻度。`UINT32_MAX` 表示光标暂不可用。`KATZE_ABSENT` 继续尝试其他数据或回到 PCM。`update_lip_sync` 的停止通知适用于两种来源。

普通模型的眨眼和口型开关通过可选的 `set_feature_mode` 传递，播放器将收到的原值与当前会话设置一起应用。`set_waiting_motion` 接收当前模型的待机动作名，`name.data` 为 `NULL` 时停止动作。`set_inertia_group` 接收脚本编码的组名和完整模式值，非零暂停该组惯性。模式变更时清除该组累积的运动。`group.data` 为 `NULL` 时恢复全部组的零模式，再按会话设置计算惯性。`refresh_effects` 通知宿主对该会话的所有现有模型重新应用效果设置，并保留各模型的覆盖值。`start_fade` 为下一次模型更新提交淡变时长，单位为毫秒，零表示直接应用。播放器在模型更新中开始和完成淡变，并按会话设置决定是否混合。`effects_active` 读取这一状态，单独的待应用请求返回 `KATZE_ABSENT`。

`set_color_filter` 可在图层合成前应用滤镜。模式一、二、三分别表示灰度、棕褐色和反色，其他值关闭滤镜。省略回调或返回 `KATZE_ABSENT` 时，播放器提供无滤镜帧，由运行时处理。

提供 `KatzeWindowHost` 后，`step` 会把脚本发出的全屏切换、最小化和关闭确认交给已注册的回调。脚本请求展示电影窗口时，`step` 调用可选的 `raise`。省略设备操作或返回 `KATZE_ABSENT` 时跳过操作，省略确认回调时按未确认处理。全屏切换回调接收当前状态，返回 `KATZE_OK` 时将报告的实际状态写入窗口配置。宿主确认关闭或脚本发送直接退出通知后，`step` 返回 `KATZE_STEP_EXITED`。省略窗口回调时，`step` 仍处理直接退出和游戏内部的任务通知，并忽略需要窗口操作的请求。应在收到退出标记后销毁会话。运行中的会话可通过可选回调 `open_system_properties`、`rebuild_menu` 和 `menu_item` 接收系统属性页及菜单通知。菜单重建使用当前调试模式。菜单项状态按脚本提交顺序送达，保留原始值。

创建会话后，`window_preferences` 返回应用配置后的窗口尺寸、全屏尺寸与全屏标记。用户配置省略的全屏尺寸分量沿用启动设置。宿主用它选择设备模式，并用 `session_info` 取得绘制和输入的逻辑尺寸。

`uses_image_cursor` 返回当前是否由游戏提供画布内的光标图像。宿主可在 `step` 后查询该值，结合指针是否位于画布内和窗口焦点决定系统光标的可见性。运行时根据输入回调的指针位置、激活和可见状态决定是否绘制游戏光标。

`set_window_state` 可在第一次 `step` 前和窗口变化后报告绘图区、原始窗口模式或实际全屏状态。矩形使用窗口客户区坐标，输入回调继续使用逻辑坐标。原始窗口模式供 FES `getconf iswindow` 查询。设置 `KATZE_WINDOW_FULLSCREEN` 时，运行时更新会话的全屏设置。缺少矩形时使用完整逻辑画面。传入 `NULL` 清除矩形和原始窗口模式，保留当前全屏设置。

`KatzeSystemHost` 提供本地日期时间、系统打开请求和系统对话框。打开与对话框操作由宿主执行，省略回调或返回 `KATZE_ABSENT` 时直接完成请求。对话框文字使用 UTF-16，打开请求使用脚本的原始编码。脚本读取当地日期时间时，宿主需通过 `local_date_time` 提供日期。

会话更新成功后，`KatzeSystemHost.clipboard` 按脚本提交顺序收到剪贴板写入请求，负责转码及写入系统剪贴板。字节串沿用脚本编码，UTF-16 使用本机字节序。宿主可在回调返回前复制文本。省略回调时，更新结束后丢弃这些请求。

`KatzeSystemHost.script_message` 接收脚本诊断。每次 `step` 返回前都会清空本轮消息，失败的更新也会交付已经发出的消息。`KATZE_TEXT_SCRIPT` 保留脚本字节，`KATZE_TEXT_UTF16` 使用本机字节序，长度按字节计。两种编码各自保持发出顺序，宿主可在回调返回前复制。省略回调时丢弃消息。

`KatzeSystemHost.native_trace` 可同步接收普通脚本调用的开始及退出事件。事件带任务编号、脚本中的原始 native 编号和字节偏移，失败标记只在对应退出事件上设置。调用可以嵌套。需要保留事件时请在回调返回前复制。

每次 `step` 后可调用 `text_entry` 读取待处理的请求编号和初始 UTF-8 文字，编号为零表示没有请求。缓冲不足时按返回的字节数重试，并使用同一次调用返回的编号和文字。宿主负责显示输入框，编辑期间可暂停向游戏传递相应的键鼠事件。宿主调用 `complete_text_entry` 提交 UTF-8 或传入 `NULL` 取消。非空指针指向空字符串时确认空值。会话更新替换请求后，旧编号的回复会返回 `accepted = 0`。

在 macOS 或 Linux 上，可用下面的命令构建并运行离屏 C 示例。它通过系统动态加载器验证 ABI，使用仓库的合成脚本与测试音频，提供内存回读和 PCM 消费，核对图像与归档导出，检查自定义解码器的输入、纹理、音轨、循环和释放，并验证外部粒子的随机数、网格、启停和释放，角色模型的资源、差分命令、效果等待和帧呈现，以及输入绑定、游戏光标、窗口控制、窗口状态查询、系统服务、剪贴板及文字输入。

```sh
cargo build --locked --release -p katze-system2-ffi
binding=crates/katze-system2-ffi
probe=target/ffi-smoke
python3 "$binding/examples/fixtures.py" "$probe"
case "$(uname -s)" in
  Darwin) library=target/release/libkatze_system2_ffi.dylib; dl_flag= ;;
  Linux) library=target/release/libkatze_system2_ffi.so; dl_flag=-ldl ;;
esac
cc -std=c11 -Wall -Wextra -Werror -pthread -I "$binding/include" \
  "$binding/examples/smoke.c" -o "$probe/host" ${dl_flag:+"$dl_flag"}
"$probe/host" "$PWD/$library" "$probe"
```

在 Windows 上，用 MinGW 的 `gcc` 编译同一份 `smoke.c`，保留 `-pthread`，传入 `katze_system2_ffi.dll` 和合成资源目录。

构建 `cargo build --locked --release -p katze-system2-host` 可得到带 MPEG 解码、文件路由、系统回退字体、软件绘制、输入和隔离存档的宿主动态库。宿主可用 `--no-default-features` 省略内置 MPEG。宿主通过 `katze_game_get_api_v1` 提供版本化函数表，也提供 `katze_system2_get_api`，声明见 `crates/katze-system2-host/katze_game_host.h`。

设置存档目录后，示例宿主将脚本文件和截图写入该目录。脚本可以使用相对路径或目录下的绝对路径，父目录须已存在。显式文件读取先在存档目录查找，再查询游戏目录和补丁。

需要由示例宿主播放 PCM 时，构建时也启用 `device-audio`。把函数表中的 `mix_stereo` 传给 `katze_game_audio_start`，并在销毁会话前调用 `katze_game_audio_stop`。同一个会话在设备播放期间由设备消费 PCM。

在 macOS，示例宿主可通过 `katze_game_attach_surface` 接收 BGRA IOSurface。`katze_game_present_surface` 在 GPU 完成后返回，`katze_game_present_surface_async` 则通过回调报告 GPU 完成状态。输出尺寸可与逻辑尺寸不同，输入仍使用逻辑坐标。

示例宿主的 `katze_game_step_async` 可将一次推进提交到会话线程。收到完成通知前，宿主应缓存输入和窗口事件。回调与已接受的工作会在销毁前结束，独立混音可在推进和呈现期间继续。`katze_game_step_async_report` 可把异步错误写入调用者提供的缓冲区，回调给出 UTF-8 实际长度。缓冲区有限时保留完整字符组成的前缀。队列拒绝请求时，通过调用线程的 `copy_last_error` 查询原因。

`katze_game_present_async_report` 以同样的完成与诊断规则提交软件呈现。收到成功回调后通过 `katze_game_pixels` 复制 BGRA 帧。
