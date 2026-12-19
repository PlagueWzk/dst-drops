# DST Drops · 饥荒联机版 B站直播掉落助手

[![GitHub 正式版](https://img.shields.io/github/v/release/PlagueWzk/dst-drops?label=Release)](https://github.com/PlagueWzk/dst-drops/releases/latest)
[![Windows x64](https://img.shields.io/badge/Windows-x64-0078D4)](https://github.com/PlagueWzk/dst-drops/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-native_streaming-B7410E)](bili/src/stream.rs)

想参加《饥荒联机版》的 B站直播掉宝，又不想一直开着直播网页？**DST Drops** 是一款低占用的 Windows 皮肤掉落助手，支持后台自动挂机、主播下播后自动换房，每 5 分钟查询一次 B 站认可的观看时长。

A lightweight **Don't Starve Together (DST)** skin drops helper for **Bilibili** on Windows. It tracks Klei campaigns, switches live rooms automatically and checks watch time reported by Bilibili. Built in Rust, with no browser or FFmpeg required for streaming.

**[下载 Windows x64 正式版](https://github.com/PlagueWzk/dst-drops/releases/latest)** · [快速开始](#快速开始) · [资源占用实测](#资源占用实测) · [命令行](#命令行) · [反馈问题](https://github.com/PlagueWzk/dst-drops/issues)

## 挂机时它会做什么？

- **查活动**　汇总科雷、Steam 和其乐的掉落消息，显示皮肤名称和北京时间倒计时。只有科雷确认活动进行中，自动模式才会连接直播间。
- **选房和换房**　从 B 站饥荒活动推荐名单中挑选正在直播的房间。桌面版连续 15 分钟没看到进度增长时，会再次查询平台，确认后尝试更换主播。
- **查掉落进度**　分开显示本次接收时长和 B 站累计时长，查看离头像、背景、皮肤的观看门槛还差多久。奖励是否到账请在游戏内核实。
- **降低后台占用**　用 Rust 接收房间提供的最低画质直播流，不解码、不渲染、不保存视频。桌面版使用 Win32 原生窗口，无需 WebView2 或 FFmpeg。

## 资源占用实测

同一直播间的两次测试中，B 站累计观看时长都增加了 **15 分钟**。独立拉流程序的平均内存占用从 226.5 MiB 降至 **8.42 MiB**，降低约 96%。

| 测试方式 | 平均工作集 | 采样峰值 | 平均 CPU |
| --- | ---: | ---: | ---: |
| Rust 原生拉流 | **8.42 MiB** | 8.59 MiB | 0.0051% |
| 旧版原生程序与 FFmpeg 解码器合计 | 226.5 MiB | 246.1 MiB | 0.30% |

原生拉流数据来自独立测试程序 `dst-drops-native.exe`，不包含桌面界面、扫码窗口和短时 curl 进程。**仍会消耗网络流量**，该房间最低档约 0.98 GB/小时，其他房间随码率变化。[查看测试条件和平台读数](#测试记录)

## 快速开始

1. [下载最新版](https://github.com/PlagueWzk/dst-drops/releases/latest) 中以 `windows-x64.zip` 结尾的压缩包，解压后双击 **`dst-drops.exe`**。Windows 需能运行自带的 PowerShell 和 `curl.exe`。
2. 点击「扫码登录」，用哔哩哔哩 App 确认。首次参与请先在[科雷账号页](https://accounts.klei.com/account/info)完成绑定。登录仅在当前进程内有效，退出后需重新扫码。未登录时点击「开始挂机」会在主窗口内显示 5 秒警告，无需关闭。登录后需再次点击「开始挂机」。
3. **房间号留空，点击「开始挂机」**。桌面版确认活动有效、账号已绑定后自动选房。想跟随指定主播，可以填写房间号，或直接展开推荐列表选择。桌面版启动时会自动加载推荐房间，点击右上角「刷新」可更新列表。
4. 可勾选「全部奖励时长达标后自动停止」（默认关闭，仅本次运行有效）。当前活动有效、账号已绑定且 B 站查询结果达到全部时长要求（目前为 180 分钟）时，程序停止拉流并暂停定时联网查询。点击「刷新」「扫码登录」或重新开始挂机可恢复查询。平台时长不代表奖励已到账。
5. 关闭窗口后程序会继续在系统托盘运行，双击托盘图标恢复。点「停止挂机」会保留活动和进度查询，右键托盘图标选择「退出程序」可完全退出。

觉得它帮你省去了反复找直播间的麻烦？欢迎点一下仓库右上角的 **Star ⭐**，下次有新皮肤时也方便找回来。

## 常见问题

### 挂了几分钟，为什么进度还没变？

桌面版每 5 分钟查询一次[哔哩哔哩饥荒活动](https://live.bilibili.com/blackboard/starve-2020-pc.html)的累计时长，平台结算也可能延迟。先确认账号绑定和当期活动，再点「检测房间」查看开播状态、分区及推荐情况。请避免同一账号同时运行多个客户端。

### 能指定主播吗？主播下播怎么办？

可以填写多个房间号，用空格或逗号分隔。挂机中修改后点「切换房间」。自动模式约每 30 秒检查下播，桌面版在指定房间不可用时改用活动推荐。若平台时长停滞又找不到其他推荐房间，会继续接收并在 5 分钟后复查。

### 会自动领奖吗？

不会。DST Drops 只跟踪饥荒活动的观看进度，不能确认奖励到账。活动资格和起算条件以 [B 站活动规则](https://www.bilibili.com/blackboard/live/starve-2020-pc.html)为准。


## 命令行

在程序目录打开 PowerShell，使用 `.\dst-drops-cli.exe menu` 进入交互菜单，或直接指定命令。

| 命令 | 功能 |
| --- | --- |
| `check` | 查询活动和预告 |
| `watch` | 仅监测活动，回车退出 |
| `auto [房间号...]` | 活动有效时扫码并拉流。房间号留空使用推荐列表，指定时仅在名单内选择。回车退出 |
| `login` / `login --once` | 扫码查询并进入菜单，加 `--once` 查询后退出 |
| `progress` | 扫码查询绑定、累计时长和奖励门槛 |
| `pick 房间号...` | 检查指定房间并选择首个在饥荒分区开播的房间 |
| `find` / `play 房间号...` | 从活动推荐或指定名单中选房，扫码后直接拉流，不检查活动时间 |
| `account` / `area` / `details` | 使用默认浏览器打开科雷账号页、饥荒分区或活动公告 |

### 独立限时测试

```powershell
.\dst-drops-native.exe --watch auto 920
```

`auto` 可换成指定房间号，最后的参数为 1～1800 秒。默认匿名拉流 30 秒，`--login` 用于扫码后仅接收和查询，`--watch` 在接收时开启直播会话。此程序不自动换房。请先确认当期活动并暂停同账号其他直播。

<details>

<summary>活动来源、检查频率与自动挂机规则</summary>

## 预告与检查频率

桌面首页的三个来源均可点击查看原文。命令行版的 check、watch 和 auto 使用相同的预告和调度逻辑。

- **官方确认**来自科雷活动接口。已公布的下一期或进行中的活动优先展示，到达开始时间后重新请求确认。
- **官方预告**来自 [Steam 公告](https://store.steampowered.com/news/app/322330)。匹配提到直播掉落的预告，并尝试读取带 PST 或 PDT 的版本更新时间。仅有更新时间时，倒计时明确指向版本更新。
- **社区预告**从[其乐饥荒分区](https://keylol.com/forum.php?mod=forumdisplay&fid=251&filter=typeid&typeid=931)发现最新直播皮肤预告。只从主帖提取明确的皮肤名和带年份的完整起止时间，按北京时间显示。预告到点后等待科雷确认，过期后不再展示。网页格式变化或缺少日期时可能无法识别。查询失败时保留本次运行内已有的有效预告并显示查询失败提示。

| 距已知开始或预告时间 | 科雷检查间隔 |
| --- | --- |
| 超过 24 小时 | 1 小时 |
| 24 小时内 | 15 分钟 |
| 1 小时内 | 5 分钟 |
| 开始前 10 分钟至预告后 1 小时 | 1 分钟 |
| 预告后 1 至 6 小时仍未确认 | 5 分钟 |

多个时间窗口重叠时取最快的检查频率。到达预告时刻、已确认的活动开始和结束时额外检查。官方确认覆盖对应预告后，按官方日程运行。没有有效预告时仍定期查询科雷，不按往期周期推算。

## 活动时间与自动播放

[科雷 CDN 活动数据](https://cdn.forums.klei.com/drops/current_campaign.json)是自动播放的唯一时间依据。读取 `Don't Starve Together` 下的 `englishName`、`campaignStart`、`campaignEnd`，将 Unix 秒转换成北京时间（UTC+8）。该地址在 [Starving For Drops](https://clifffordw.github.io/ClifffWidgets/Webpage/index.html) 中也有使用。它是公开数据文件，格式可能变化。

| 状态 | 显示和调度 |
| --- | --- |
| 即将开始 | 显示下次开始时间和倒计时。到点重新查询，确认进行中后才播放 |
| 进行中 | 包含开始时刻，不含截止时刻。显示截止时间及剩余天、时、分、秒 |
| 已结束 | 停止自动播放。若有新预告则展示预计时间 |
| 暂无活动记录 | 游戏条目明确为空，等待后续刷新 |
| 状态未知 | 请求失败、缺少游戏条目或时间无效时停止自动播放，内存中的旧记录仅供参考，最多 5 分钟后重试 |

该文件只提供一个活动窗口，不区分直播平台。**按此窗口播放不保证 B 站同步开放或计入时长。** 预告可以调整检查频率，不能触发播放。新活动若没有提前列出，可能到下次轮询才会发现。

</details>

## 测试记录

<details>

<summary>展开查看两次拉流实测与早期对照结果</summary>

### 2026-12-19 Rust 原生拉流实测

在推荐房间 21167793 运行 `--watch auto 920`，FLV/AVC 实际最低档 QN 250。接收 920.07 秒，媒体时间 928.03 秒，共 27,842 个视频标签，15 次上报成功。饥荒 `Famine/userWatchTime` 在开始、300、600、900、920 秒返回 20,700、21,000、21,300、21,600、21,600 秒。单次实验确认增长 900 秒，未验证奖励到账。

稳定拉流期间约 901 秒，每 10 秒采样一次，共 91 次。主进程工作集平均 8.42 MiB，采样峰值 8.59 MiB，私有提交平均 2.23 MiB。按 16 个逻辑处理器折算，主进程平均 CPU 约 0.0051%，不含扫码窗口与短时 curl 子进程。收到 FLV 数据 251,178,989 字节，平均 2.184 Mbps，折合约 0.98 GB/小时，不含协议开销。与下方旧版相比，封装和传输方式也有变化。

### 2026-12-19 旧版 FFmpeg 解码对照

在活动推荐房间 21167793 运行 `--watch auto 920`，程序未启动浏览器。实际经过 918 秒，解码 920 秒、27,599 帧，15 次会话上报成功。`Famine/userWatchTime` 在开始、300、600、900 秒和结束时依次返回 19,800、20,100、20,400、20,700、20,700 秒。单次实测平台增加 15 分钟，未验证奖励到账。

播放期间约 801 秒内每 10 秒采样一次，原生程序与 FFmpeg 合计工作集平均 226.5 MiB，采样峰值 246.1 MiB。按 16 个逻辑处理器折算，平均 CPU 约 0.30%。未统计独立显存和短时 curl 进程。这次测试保留了真实视频流和解码，未验证仅靠会话能否计时。

同一已领完奖励的账号在活动推荐房间 21167793 的对照结果如下。

| 播放方式 | 本地播放 | B 站活动累计 |
| --- | --- | --- |
| 扫码登录后直接解码 | 920 秒，27,804 帧 | 255 → 255 分钟 |
| 官方直播页，两次保留直播统计连接 | 各约 6 分钟 | 255 → 260 → 265 分钟 |
| 官方直播页，临时过滤直播统计域名 | 360 秒 | 265 → 265 分钟 |

恢复网络请求后单独查询仍为 265 分钟。这组结果支持直播间统计服务参与计时，无法确定服务端完整判定条件。过滤覆盖整个统计域名，未单独验证某一请求的作用。实验代码已移除。活动资格和起算条件见 [B 站活动规则](https://www.bilibili.com/blackboard/live/starve-2020-pc.html)。

</details>

## 构建与测试

发布包使用支持 Rust 2024 edition 的 `x86_64-pc-windows-msvc` 工具链。安装 Visual Studio C++ Build Tools 和 Windows SDK 后，在 x64 Developer PowerShell 中执行以下命令，确保能找到 `rc.exe`。

```powershell
$env:CARGO_HOME = "$PWD\.cargo-home"
.\build.ps1
cargo test --locked
```

## 数据来源

- [科雷当期链接](https://klei.gg/currentdrop)及 [Steam 公告](https://store.steampowered.com/news/app/322330)
- [饥荒维基的直播掉落记录](https://dontstarve.huijiwiki.com/wiki/直播掉落)提供历史日期、绑定说明和 30 / 90 / 180 分钟累计门槛
- [B 站分区列表](https://api.live.bilibili.com/room/v1/Area/getList)中饥荒为 6 / 218。房间状态取自 B 站 room/v1/Room/get_info，接口可用性可能变化。

## 致谢

会话生命周期参考 [BiliDropsHelper](https://github.com/Sierror0908/BiliDropsHelper/blob/68ce894c99d3d159bf1eacaaba949c47aadcc630/src-tauri/src/manager.rs#L1624) 和 [BiliBiliDropsMiner](https://github.com/mi0e/BiliBiliDropsMiner/blob/f14de37b0517c3f9e72c6efcb8330ea7f4a0cec4/bilibili_drops_miner/x25kn_worker.py#L121）。
