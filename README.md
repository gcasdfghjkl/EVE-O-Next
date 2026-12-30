# EVE-O Next

> **纯 Rust 原生单文件 EVE Online 多开实时预览、瞬时热键轮换与战术增强工具（Windows 10 / 11 x64）**
>
> **Author**: `black meow cat` · **Version**: `v1.1.2` · **License**: `WTFPL`

[![Version](https://img.shields.io/badge/version-v1.1.2-38bdf8?style=flat-square)](https://github.com/gcasdfghjkl/EVE-O-Next/releases)
[![Engine](https://img.shields.io/badge/engine-100%25%20Pure%20Rust%20x64-f97316?style=flat-square)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20x64-0ea5e9?style=flat-square)](#快速上手-quick-start)
[![Footprint](https://img.shields.io/badge/single--file-~1.59%20MB%20EXE-10b981?style=flat-square)](#性能与资源指标实测)
[![License](https://img.shields.io/badge/license-WTFPL-a855f7?style=flat-square)](./LICENSE)

---

## 项目简介 (Introduction)

**EVE-O Next** 是受 EVE Online 社区经典多开工具 **EVE-O Preview** 启发，由 **`black meow cat`** 使用 **100% 纯原生 Rust（`Win32` / `DWM` / `WASAPI`）+ 离线单文件 `WebView2` 战术指挥界面** 从零完全重写（Clean-room Rewrite）的新一代多客户端窗口管理与战术辅助工具。

针对高分辨率多显示器（如 `2K + 4K` 混排无边框全屏）与重度多开场景下的切窗延迟、内存驻留与本地日志膨胀痛点，**EVE-O Next** 彻底摒弃了传统的 `.NET` / `Avalonia` / `SkiaSharp` / `WPF` / `WinForms` 图形框架与 `SQLite` 数据库落盘机制：

- **真正单文件便携（`~1.59 MB` 单个 `.exe`）**：**零 `.NET` 运行时依赖**、零外挂散落 DLL。内置网页界面、高清多尺寸图标与 `292 KB` 纯 Rust 原生 DX11/Wwise 伴生模块（仅在开启限帧或单音效静音时按需哈希释放，关闭时**零释放、零注入**）。
- **托盘挂机零浏览器内存**：打开设置时按需挂载系统内置 `Edge WebView2`；**一旦关闭设置窗口收起到系统托盘，所有 `msedgewebview2.exe` 渲染子进程立即 100% 销毁归零（`~300 MB → 0 MB`）**，仅留 `~2 MB`（7 开实时缩略图下仅 `~10.8 MB`）纯原生 Win32/DWM 引擎静默运行。
- **零 SQLite 磁盘膨胀（`380+ MB → 0 MB`）**：纯内存流式增量追踪 EVE 本地战斗与聊天日志（句柄常驻化，实测吞吐 `600,000+ 行/秒`），告别上百兆 `Combat.sqlite` 反复全表扫描占满单核 CPU。

---

## 核心特性 (Key Features)

### 1. 瞬时无边框全屏切窗与防吞键轮换引擎
- **确定性逻辑轮换游标 + 连按消息队列合并**：专为多屏 `2560×1440` / `3840×2160` 无边框全屏 DX11 交换链切换优化——无视切窗过渡期 `GetForegroundWindow()` 短暂滞后或返回 `0`，**连续快速按键 `N` 次严格前进 `N` 步，绝不吞键、绝不跳回首账号**，并合并积压热键消息直接切向最终目标，消除中间客户端反复闪屏。
- **`< 0.3 ms` 缩略图激活边框同步重绘**：按下热键瞬间立即通过 `UpdateWindow` 同步翻转目标缩略图高亮边框，视觉反馈零定时器延迟、零回闪。
- **独立实时热键线程与全键位录制**：`WH_KEYBOARD_LL` / `WH_MOUSE_LL` 运行于独立实时消息泵线程，并内置 `GetAsyncKeyState` 物理状态自愈（彻底解决锁屏 / UAC 丢失松键事件导致的热键假死）；支持全键盘组合键、小键盘运算符以及**鼠标中键/侧键（`MButton` / `XButton1` / `XButton2`）**直接录制。
- **智能账号关联**：自动将尚未进游戏的 EVE 登录器窗口按账号与角色绑定纳入轮换队列，从浏览器/聊天软件切回时优先回到刚驾驶的舰船。

### 2. 原生 DWM 硬件合成缩略图与多屏停靠区 (Regions)
- **按游戏比例排列**：新建停靠组时自动使用组内游戏画面的宽高比。旧组在「缩略图 → 停靠区」选中后点「按游戏比例排列」，保留左上角和角色顺序。以缩略图宽度为基准，各客户端分别计算高度，按最高的窗口对齐行。最小化沿用本次运行中最近测得的尺寸，整组没有可用游戏画面时才用默认宽高。手动修改组宽高可恢复自定义平铺。
- **一键编组**：在「缩略图 → 停靠区」选「全部在线 EVE」或指定轮换组，先看编号，再点「一键编组」。首次读取旧配置时优先采用轮换预设，新增未排序窗口排在最后。重复编组同一批窗口会保留停靠位置和尺寸。
- **整组移动与单窗归位**：右拖组内任一缩略图移动整组，按 `Shift` 暂停吸附。`Alt` + 右拖到组外可移出一个窗口。开启「拖入编组」后，普通右拖回组按原序归位；想指定位置则按住 `Alt` 再右拖，看到目标格绿色边框和插入序号后松手，其余窗口依次让位。
- **同步排序**：可拖动「窗口 → 窗口列表」的行，或在停靠组、热键轮换组里拖动或点箭头。排序只调整共有成员，不会添加热键组成员。多个预设重叠时，全部在线按首次收录该窗口的预设排序；指定轮换组则跟随该组。
- **布局微调与撤销**：在多屏画布上拖动编号色块或四角，或在屏幕上编辑。支持负坐标副屏。设置页和右键菜单共用最近 25 步布局撤销，切换配置时清空。
- **零拷贝 DWM 实时预览**：支持自由缩放、透明度、宽高比锁定、九宫格悬停放大、停靠区自动网格平铺和 `PrintWindow` 兼容捕获模式。
- **无漂移窗口位置记忆**：统一屏幕坐标系记忆与还原各角色游戏窗口位置及最大化状态，杜绝多次切窗后游戏窗口逐次下移；支持一键最小化非活跃客户端并豁免优先客户端（Priority Clients）。

### 3. 单文件内置 Robin 引擎 & 零注入 WASAPI 后台音量控制
- **三级动态 DX11 限帧（可选）**：通过内嵌的纯 Rust `Eve-O-Preview.Robin.dll` 精准控制**前台活跃（Focused）**、**预切换预热（Predicted）**与**后台挂机（Background）**三档帧率，在轮换组即将切到下一账号前提前解除帧率限制。
- **零异常原子跳板 Wwise 单音效静音（可选）**：采用 x64 序言指令边界解码 + 邻近跳板 + `AtomicU64` 原子跳转（零 `PAGE_GUARD` 页异常开销），精准屏蔽星门跃迁通道音（Jump Gate Tunnel）、星系横幅音（Location Banner）或任意自定义 Wwise Event ID，同时完整保留结构警报声。
- **零注入 WASAPI 后台音量压制**：完全不注入游戏进程，直接通过 Windows Core Audio (`ISimpleAudioVolume`) 自动将非当前前台的 EVE 客户端静音（`0%`）或压低至指定百分比（`10% / 25% / 50% / 75%`），切回前台瞬间恢复，关闭开关或退出程序自动无损还原所有音频会话。
- **智能 CPU 亲和性调度**：自动识别处理器拓扑，为前台、预切换与后台客户端分层分配 CPU 核心集合，并在退出时自动还原系统默认全核调度。

### 4. 零 SQLite 实时战斗遥测 HUD（原生中英双语日志）
- 原生支持**简体中文与英文** EVE 客户端 `Gamelogs` 与 `Local/本地` `Chatlogs`（涵盖伤害命中、远程护盾/装甲维修、过门/离站/频道星系切换与赏金结算）。
- 缩略图使用逐像素透明合成与圆角描边，显示**承伤 DPS、输出 DPS、遥修速率、当前星系与最新伤害事件**；受击时支持渐变或闪烁警报。
- 在「缩略图 → 文字」里可分别开关标题、星系和战斗文字，独立调整字体、字号、粗体、颜色、描边、九宫格位置和 X/Y 偏移。描边宽度设为 0 即可关闭。标题随当前配置保存，星系和战斗文字各自全局保存；隐藏战斗文字不会关闭日志跟踪或受击警报。
- 「高清文字（4× 采样）」默认开启，三组文字都按横纵各 4 倍绘制后缩回原尺寸，单独增强细笔画对比度。关闭可切回原版。设置页仅模拟布局，请在实际缩略图上比较效果；192×108、11 磅时建议先试 1 像素描边。
- 点击字体名称右侧的下拉箭头，搜索 Windows 已安装字体并比较字样。当前字体和常用字体排在前面，支持方向键、Enter 选用、Esc 取消；仍可直接输入字体名。安装新字体后重新打开选择器即可刷新列表。
- 点击「对齐到标题」只复制标题的位置和偏移，不改变字体和颜色。同一位置从上到下按标题、星系、战斗数据排列。旧版共用的字体、字号与描边会自动复制给星系，原先跟随战斗的星系会保留升级时的位置，之后可独立调整。
- 星系名称按日志原文显示。建议在「运行 → 日志与警报」中选择 `Documents\EVE\logs`，同时读取游戏日志和本地频道；也可单独选择 `Gamelogs` 或 `Chatlogs`。每个角色按事件时间更新，同秒优先采用本地频道确认，普通跃迁不会更改星系。

### 5. 配置界面与旧配置迁移
- 顶部按「总览、窗口、缩略图、热键、运行、设置」分区。总览中可以聚焦窗口、查看星系和战斗数据、调整常用开关。按 `Ctrl+K` 搜索「字体」「编组」等关键词直接跳转。
- 内置 **简体中文 / English** 一键切换、**4 套视觉主题**（星港夜蓝 `Tactical` / 黑曜 OLED `Obsidian` / 极光星云 `Aurora` / 明晰昼间 `Light`）与自定义右键菜单排序。
- 缩略图上单击右键打开菜单，按住右键拖动可移动缩略图，`Shift + 右键` 切换多选。主菜单和子菜单按所选菜单主题配色；开启 Windows 高对比度时使用系统菜单。
- **一键导入原版配置**：自动解析并迁入原版 `EVE-O Preview` 目录下的 `Profiles\*\EVE-O Preview.json` 与全局设置（完整保留角色缩略图布局、客户端窗口坐标、轮换分组、快捷键与字体配色）。

---

## 性能与资源指标实测

测试环境：Windows 11 x64（AMD Ryzen 7 9800X3D 16 线程 / RTX 5080 / 同时在线运行 **7 个 EVE Online 客户端**，含 `6× 2560×1440` + `1× 3840×2160`）：

| 指标 | 传统框架方案 (`EVE-O Preview`) | **EVE-O Next (`v1.0.6` · Pure Rust)** |
| --- | ---: | ---: |
| 发布形态与总体积 | `35.54 MB`（主程序 + 外置 DLL） | **`1.44 MB`（纯单文件 EXE，缩小 ~25×）** |
| `.NET` 运行时依赖 | 需安装 `.NET 10 Runtime` | **零 `.NET` 依赖（双击即用）** |
| 伴生 DX11/Wwise 模块 | `2.70 MB`（.NET NativeAOT + GC） | **`287 KB`（零依赖纯 Rust 内嵌，零 GC）** |
| 战斗日志磁盘数据库 | `380+ MB` `Combat.sqlite` + WAL | **`0 MB`（纯内存环形缓冲 + 常驻句柄）** |
| 50,000 行中英战斗日志解析 | SQLite 查询与反序列化受限 | **`~82 ms`（`608,000+ 行/秒`）** |
| 托盘空载私有内存 | `~110 – 180 MB`（UI 框架常驻） | **`~2.1 MB`** |
| 7 开 EVE 实时预览后台内存 | `~140 – 220 MB` | **`~10.8 MB` 宿主 + `0 MB` WebView2** |

---

## 快速上手 (Quick Start)

1. **下载单文件程序**：前往 [GitHub Releases](https://github.com/gcasdfghjkl/EVE-O-Next/releases) 下载最新的 `eve-o-next.exe`，放入任意独立便携目录（例如 `D:\Tools\EVE-O Next\`）。
2. **设置游戏显示模式**：将所有 EVE Online 客户端显示模式设为 **固定窗口（Fixed Window）** 或 **窗口模式（Window Mode）**（Windows DWM 不支持独占全屏实时缩略图；如需开启 Robin 限帧，建议使用 **DirectX 11** 启动游戏）。
3. **启动与打开主界面**：
   - 先退出旧版 `EVE-O Preview.exe`（避免全局快捷键或命名管道冲突）。
   - 双击运行 `eve-o-next.exe`。若开启了“启动最小化到托盘”，**单击或双击右下角系统托盘图标**（Windows 11 首次运行可能收在任务栏 `^` 隐藏图标托盘中，可直接拖出固定到任务栏）即可呼出设置界面；也可使用命令行 `eve-o-next.exe --no-tray-start` 强制首屏打开界面。
   - 若 BitDock 刷新后图标消失，再次双击同一路径的 `eve-o-next.exe` 即可重新注册托盘图标并打开设置，不会启动第二个常驻实例。更新版本时，请先在设置界面点击「退出」，再启动新版。
4. **（可选）导入旧版配置**：在 **「设置 → 配置管理」** 中填入原有 `EVE-O Preview` 目录路径，点击 **立即导入配置**。从 EVE-O Next 升级无需重新导入。

---

## 从源码构建 (Build from Source)

环境要求：Windows 10/11 x64 + Rust 工具链（`stable-x86_64-pc-windows-gnu` 或 `msvc`，无需额外安装 CMake / LLVM / .NET SDK）。

```powershell
# 一键编译内置 Robin 伴生 DLL + 单文件主程序并运行全套单元测试与 --self-test 自检
powershell -ExecutionPolicy Bypass -File .\build_release.ps1
```

发布脚本先在构建目录自检，通过后才更新 `dist\rust\eve-o-next.exe` 与校验文件。旧程序按版本和哈希保存在 `dist\versions` 下，不改动配置和运行目录。回退时先退出程序，再将备份中的程序及校验文件复制回 `dist\rust`。

也可以分步手动构建：

```powershell
# 1. 编译纯 Rust 伴生模块 (robin-rs)
cd robin-rs
cargo test
cargo build --release
Copy-Item target\release\eve_o_preview_robin.dll Eve-O-Preview.Robin.dll -Force

# 2. 编译单文件主程序 (rust，编译期自动内嵌 Eve-O-Preview.Robin.dll 与 ui/index.html)
cd ..\rust
cargo test
cargo build --release
.\target\release\eve-o-next.exe --self-test
```

### 仓库结构

```text
EVE-O-Next/
├── rust/                # 纯 Rust 原生主程序（Win32/DWM 缩略图、双缓冲 HUD、热键线程、WASAPI、内存日志引擎、COFF 图标嵌入）
├── robin-rs/            # 零第三方依赖纯 Rust x64 伴生 DLL（DX11 Present/Present1 限帧 & Wwise 原子跳板静音）
├── ui/                  # WebView2 离线界面及内嵌背景（中英双语、4 主题、6 分区 16 页）
├── tests/workspace.py   # Windows 下用 Python 3 和 Edge 运行离线页面回归测试
├── CONTRACT.md          # 前后端 JSON RPC、配置文件 Schema 与 Robin 命名管道二进制协议规范
├── build_release.ps1    # 一键构建、测试与自检打包脚本
└── LICENSE              # WTFPL 许可证
```

---

## 项目来源与鸣谢 (Origin & Acknowledgments)

**EVE-O Next** 的全部源码（`rust/`、`robin-rs/`、`ui/`）与图标资源均由 **`black meow cat`** 从零独立编写，**未复制原版项目的任何 C# / Avalonia 代码**；但本项目的功能设计理念、旧版 `.json` 配置文件兼容格式以及 `Robin` 进程间通信协议思路，深深植根并受益于新伊甸社区薪火相传的开源多开项目 **EVE-O Preview**。

谨向原项目及历代开源贡献者致以诚挚谢意：

- **[EveOPlus/eve-o-preview](https://github.com/EveOPlus/eve-o-preview)（现代功能演进分支）**：感谢维护者 **Aura Asuna** 在现代停靠区（Regions）、战斗日志增强（Combat Augments）以及 `Robin` DX11 限帧 / Wwise 选择性静音伴生设计上的出色探索与开源分享。
- **[Phrynohyas/eve-o-preview](https://github.com/Phrynohyas/eve-o-preview)（经典社区维护分支）**：感谢 **Phrynohyas Tig-Rah** 多年来对 EVE-O Preview 的长期维护与版本迭代。
- **EVE-O Preview 原始项目与早期先驱**：感谢原项目创始人 **StinkRay**（[原始 Bitbucket 仓库](https://bitbucket.org/ulph/eve-o-preview-git) · [EVE 官方论坛原帖](https://forums.eveonline.com/t/4202)），以及 **Makari Aeron**、**CCP FoxFour** 与所有为 EVE 多开体验贡献过智慧的开发者与飞行员们。

---

## 合规说明、免责声明与许可证 (EULA, Disclaimer & License)

1. **EVE Online EULA 合规原则**：
   - 本工具仅提供基于 Windows DWM 的实时窗口预览与**单客户端窗口焦点切换**，**绝不包含任何键盘/鼠标输入广播（Input Broadcasting）、多客户端同步操作、宏连发或自动化脚本功能**。
   - 请始终在遵守 [EVE Online EULA](https://www.eveonline.com/legal/eula) 及服务器规则的前提下使用本工具。
   - **可选注入提示**：基础缩略图预览、快捷键轮换、窗口位置记忆、零 SQLite 战斗日志 HUD 以及 **WASAPI 后台客户端静音/压低音量** 均为 **100% 外部零注入模式**；仅当你主动开启「DX11 Robin 帧率限制」或「Wwise 单音效静音」开关时，才会向游戏进程加载伴生模块。第三方工具存在客观环境风险，使用者需自行承担相关责任。
2. **商标与非官方声明**：
   - *EVE Online* 及相关名称、标志与世界观素材均为 **CCP hf.**（及相关权利方）的知识产权。**EVE-O Next** 是玩家独立开发的非官方开源工具，与 CCP hf. 没有任何隶属、合作或官方背书关系。
3. **开源许可证**：
   - Copyright © 2026 **`black meow cat`**.
   - 本项目基于 **[WTFPL (Do What The Fuck You Want To Public License, Version 2)](./LICENSE)** 发布。

---

## English Summary

**EVE-O Next (`v1.1.2`)** by **`black meow cat`** is a clean-room, **100% pure native Rust (`x86_64`)** single-file multi-client preview manager and instant hotkey switcher for *EVE Online* on Windows 10/11:

- **Zero `.NET` runtime, zero loose DLLs, zero SQLite disk bloat (`0 MB`), and zero idle WebView2 RAM** (`msedgewebview2.exe` processes completely terminate when closed to the system tray, leaving `~2 MB` idle / `~10.8 MB` with 7 live DWM thumbnails).
- **Deterministic multi-monitor borderless-fullscreen hotkey cycling** with burst queue coalescing, `< 0.3 ms` synchronous active-border repainting, dedicated low-level keyboard/mouse hook thread, and full mouse middle/side button support.
- **Built-in `292 KB` pure-Rust Robin companion module** (lazy on-demand extraction for 3-tier DX11 FPS limiting & zero-exception atomic trampoline Wwise selective audio muting) + **100% zero-injection WASAPI background client volume muting/attenuation**.
- **Thumbnails → Docks**: pick all online EVE windows or a cycle group and select **Group now**. Right-drag any member to move the entire dock. Hold Shift to bypass snapping, or Alt before dragging to move just one window. The layout editor and context menu share 25 undo steps.
- **Bilingual (`zh-CN` / `en`) WebView2 UI** with 6 sections, 4 themes, Ctrl+K search, in-memory combat telemetry HUD, and **1-click legacy `EVE-O Preview` profile importer**.
- **Credits**: Inspired by the classic open-source **EVE-O Preview** project — special thanks to **StinkRay**, **Phrynohyas Tig-Rah**, **Makari Aeron**, **CCP FoxFour**, and **Aura Asuna** ([EveOPlus/eve-o-preview](https://github.com/EveOPlus/eve-o-preview)). Licensed under **[WTFPL](./LICENSE)**.

*Fly safe in New Eden. o7 — black meow cat*
