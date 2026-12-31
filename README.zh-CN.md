# EVE-O Next

[English](./README.md) · **简体中文**

## EVE 七开实测：托盘预览资源占用

| 预览工具指标 | EVE-O Preview Asuna 10.1.0.34 | EVE-O Next 1.1.0 | 降幅 |
| --- | ---: | ---: | ---: |
| 平均 CPU 占用 | 1.616% | **0.074%** | **95.4%** |
| 私有工作集（独占物理内存） | 178.26 MiB | **8.66 MiB** | **95.1%** |
| 私有提交 | 348.48 MiB | **12.06 MiB** | **96.5%** |
| 总工作集 | 384.79 MiB | **40.85 MiB** | **89.4%** |
| CPU 占用第 95 百分位 | 1.902% | **0.149%** | **92.1%** |

两款工具均收起设置页，保持 7 个实时缩略图可见。表中只统计预览工具及其子进程，不包含游戏本身，也不代表游戏帧率提升。

<details>
<summary>测试环境与限制 · 2026 年 12 月 30 日</summary>

- Windows 11、Ryzen 7 9800X3D（16 逻辑线程）、RTX 5080。双方均使用 192 × 108 缩略图，刷新间隔 500 毫秒，开启战斗日志，关闭限帧。
- 同一台电脑先后各测约 60 秒，各采集 31 个数据点。CPU 按整机总算力计算，内存取采样均值。计入 Asuna 伴随进程，不计 EVE、游戏内 Robin、DWM 及 GPU 开销。
- Next 开启编组、自动 CPU 亲和性和比例锁定，Asuna 未开启。游戏活动也有变化。这是两套实际配置的单次对比，不是最新版的严格控制变量测试。

</details>

## 项目简介

在一个屏幕上查看多个 EVE Online 客户端。点一下实时缩略图切换角色，或按热键依次切换。常用角色可以编成一组，整组拖到另一块屏幕。

**[下载 Windows x64 版](https://github.com/gcasdfghjkl/EVE-O-Next/releases/latest/download/eve-o-next.exe)** · [更新说明与校验文件](https://github.com/gcasdfghjkl/EVE-O-Next/releases/latest) · [快速上手](#快速上手)

Windows 10 / 11 x64 · 单文件便携版 · Rust · 作者：black meow cat · [WTFPL](./LICENSE)

![舰队总览：示例角色、所在星系和战斗状态](./docs/overview.zh-CN.png)

---

## 快速上手

1. 下载 `eve-o-next.exe`，放到可写的独立文件夹。无需安装 .NET；设置页需要 Microsoft Edge WebView2 运行时。升级时先完全退出旧版，再覆盖同目录的程序，保留配置文件。
2. 将 EVE 客户端设为**固定窗口**或**窗口模式**，不要使用独占全屏。退出旧版 EVE-O Preview，避免快捷键冲突。
3. 运行程序，打开**缩略图 → 停靠区**，选「全部在线 EVE」，确认顺序后点**一键编组**。右键拖动任一成员移动整组，按住 `Alt` 再右拖只移动一个。
4. 在**热键 → 轮换组**设置切换顺序。原版用户可在**设置 → 配置管理**导入旧目录。按 `Ctrl+K` 可搜索功能。

如果只看到托盘图标，点击它或再次打开同一个程序即可唤出设置页。也可以用 `eve-o-next.exe --no-tray-start` 启动。

### 下载校验与签名

从 v1.1.3 起，正式版主程序带有 `black meow cat` 的 SHA-256 Authenticode **自签名**。文件属性的「详细信息」显示版本号，「数字签名」显示签名者。证书未经公共 CA 验证，Windows 可能仍提示发布者未知。请勿将其导入受信任的根证书库。

在下载目录运行 `Get-FileHash .\eve-o-next.exe -Algorithm SHA256`，与[最新正式版](https://github.com/gcasdfghjkl/EVE-O-Next/releases/latest)的 `SHA256SUMS.txt` 核对。签名验证步骤和证书指纹见[校验指南](./docs/signing.md)。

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

## 历史测试：v1.0.6 的体积与资源占用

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

*Fly safe in New Eden. o7 — black meow cat*
