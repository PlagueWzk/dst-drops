# dst-drops

《饥荒联机版》直播掉落助手，使用 **Rust + Microsoft Edge WebView2**。

**本项目只开发、测试和维护 Windows 版本。** 当前发布目标为 Windows x64。Linux、macOS、iOS、Android 等其他平台由下游用户自行适配，上游不提供跨平台兼容层。

## 快速开始

[下载 Windows x64 Beta](https://github.com/PlagueWzk/dst-drops/releases/tag/v0.1.0-beta.1)，选择以 `windows-x64.zip` 结尾的附件，解压后双击 **dst-drops.exe**。桌面客户端不需要终端，命令行版 `dst-drops-cli.exe` 可选。

发布包已静态链接 WebView2 加载器。电脑仍需安装 Microsoft Edge WebView2 Runtime，并能运行 Windows 自带的 curl.exe。未安装运行时可从 [微软网站](https://developer.microsoft.com/microsoft-edge/webview2/) 获取 Evergreen Runtime。

如果启动时提示缺少 `VCRUNTIME140.dll` 或 `VCRUNTIME140_1.dll`，请安装微软的 [Visual C++ 运行库（x64）](https://aka.ms/vs/17/release/vc_redist.x64.exe)。

1. 启动后自动查询科雷活动、Steam 官方预告、其乐社区预告和 B 站进度。预告每小时刷新，科雷接口临近活动时加密查询，平台时长每 5 分钟刷新。右上角可手动刷新。
2. 点击「登录 B 站」，在官方页面扫码，完成后关闭登录窗口。主窗口会重新查询账号绑定状态。遇到未绑定提示时，先在科雷官网绑定后再刷新。
3. 首页将预告皮肤与已确认的奖励图分开显示。奖励图来自科雷 CDN。B 站时长没有期次标记，活动已结束时只列出上期门槛。播放中可分别查看平台累计与本地播放时长。
4. 需要自动播放时点击「开启自动挂机」。桌面版必须同时确认有活动和 B 站已绑定，才会尝试播放。房间号可以留空，或填写当期认证房间，多个用逗号或空格分隔。
5. 点击「停止自动挂机」只停止播放调度，查询继续。下次启动默认只查询。

## 系统托盘

主窗口右上角的 × 或 Alt+F4 会隐藏窗口，保留自动查询和已开启的挂机任务。最小化仍保留任务栏按钮。登录窗口可单独关闭。

- 双击通知区域的绿色篝火图标恢复主窗口。若未显示，展开任务栏的隐藏图标。
- 右键图标可选择「打开 DST Drops」或「退出程序」。退出会停止挂机并移除托盘图标。
- 应用图标已嵌入 EXE，无需另行分发 ICO。GNU 构建使用 MinGW 附带的 `windres.exe` 编译图标资源。

## 命令行版

在项目根目录用 PowerShell 运行以下命令。

```powershell
.\target\release\dst-drops-cli.exe login
.\target\release\dst-drops-cli.exe progress
.\target\release\dst-drops-cli.exe check
.\target\release\dst-drops-cli.exe auto
```

1. `login` 显示内置的 B 站官方登录页。使用已与科雷绑定的 B 站账号扫码，确认登录成功后关闭窗口即可返回终端主菜单。输入 1 查看绑定和进度，输入 3 自动挂机，按回车停止挂机并返回菜单，输入 Q 后按回车退出。关闭登录页本身不代表登录成功。
2. `check` 查看科雷活动时间和 Steam 消息。仅需倒计时用 `watch`。希望按科雷活动时间自动播放时用 `auto`，可追加一个或多个已核实的 B 站房间号。
3. 保持终端运行，按回车退出。自动模式按活动时间调整检查频率，已知活动开始和截止时会额外检查。首次发现进行中的活动即尝试播放。到达已知截止时间时停止播放器，调度器继续等待下一期。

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
| 已结束 | 停止自动播放。若有新预告则展示预计时间，旧图仍标记为上期奖励 |
| 暂无活动记录 | 游戏条目明确为空，等待后续刷新 |
| 状态未知 | 请求失败、缺少游戏条目或时间无效时停止自动播放，内存中的旧记录仅供参考，最多 5 分钟后重试 |

该文件只提供一个活动窗口，不区分直播平台。**按此窗口播放不保证 B 站同步开放或计入时长。** 预告可以调整检查频率，不能触发播放。新活动若没有提前列出，可能到下次轮询才会发现。

无房间号时，`auto` 调用 `find`，在隐藏的 WebView2 窗口搜索饥荒直播，查询最多 5 个标题包含“饥荒”且标有“直播中”的房间。有房间号时调用 `play`，只在指定名单内选择。两者都会选择首个在饥荒分区开播的房间静音播放。搜索 30 秒未识别候选房间或连续 60 秒未检测到播放进展时播放器退出，自动模式在活动内等 60 秒再尝试，可能再次选中同一房间。程序不检测奖励到账，可能持续播放到活动截止，请按需手动停止。

**分区匹配不能证明主播获得活动认证。** 已知当期认证房间号时，建议指定房间。命令行版不会拦截未登录播放，匿名播放也可能产生本地时长。

## 其他命令

| 命令 | 用途 |
| --- | --- |
| `menu` | 直接进入终端主菜单 |
| `login --once` | 单独打开登录窗口，关闭后结束命令，供脚本调用 |
| `check`（默认） | 查询一次科雷活动状态、倒计时和最近 30 篇 Steam 官方公告中的掉落消息 |
| `progress` | 用内置 WebView2 的登录状态查询 B 站绑定、累计观看时长及各档还差多久 |
| `watch` | 持续监测和倒计时，不自动播放 |
| `auto [房间号...]` | 持续监测并按科雷时间自动播放，按回车停止 |
| `find` | 立即自动选房并播放，忽略活动时间 |
| `pick 房间号1 房间号2` | 按顺序筛选一个或多个数字房间号，仅输出选房结果 |
| `play 房间号1 房间号2` | 按同样规则选房并用 WebView2 隐藏播放 |
| `account` | 用默认浏览器打开科雷账号页，供手动核对绑定 |
| `area` | 用默认浏览器打开 B 站饥荒分区 |
| `details` | 用默认浏览器打开科雷掉落公告，链接可能仍指向上期 |

独立执行 `find` 和 `play` 时不受调度器控制。Steam 公告摘要依赖英文关键词和链接格式，可能漏报。

## 登录与计时

- WebView2 将登录状态、缓存等保存在 `%LOCALAPPDATA%\dst-drops\WebView2`，与日常 Edge 配置隔离。不要分享或提交此目录。会话过期时重新运行 `login`。
- 程序不导出 Cookie、令牌或密码。旧版 `extension/` 浏览器扩展不参与 Windows 客户端运行。
- 本地计时按网页中最宽视频元素的播放位置变化估算，可能受广告、卡顿或挂起影响。
- 平台时长来自 [B 站活动页](https://live.bilibili.com/blackboard/starve-2020-pc.html) 使用的 `Famine/userWatchTime` 接口。进入房间时查询一次，之后每 5 分钟刷新。未登录、未绑定和查询失败时不显示为 0 分钟。日常 Edge 中的登录不适用于这里。
- B 站活动页的奖励图片可能过期，程序不读取图片来判断活动。绑定后须在[有活动资格的直播间](https://link.bilibili.com/p/eden/news#/newsDetail?id=1891)观看满 5 分钟才开始计时，多个房间不叠加，每期开始时清零。30、90、180 分钟为页面显示的累计门槛。
- 时长接口未提供可核对的科雷活动期次。即使显示达标，程序也不会按该值自动停播或判定到账。按页面说明，活动期间还需至少登录一次游戏，符合条件的奖励在达标后 3 个工作日内发放。

## 构建与测试

发布包使用支持 Rust 2024 edition 的 `x86_64-pc-windows-msvc` 工具链。安装 Visual Studio C++ Build Tools 和 Windows SDK 后，在 x64 Developer PowerShell 中执行以下命令，确保能找到 `rc.exe`。使用 `x86_64-pc-windows-gnu` 工具链时，脚本会将所需的 WebView2Loader.dll 复制到可执行文件旁。

```powershell
$env:CARGO_HOME = "$PWD\.cargo-home"
.\build.ps1
cargo test --locked
```

## 数据来源

- [科雷当期链接](https://klei.gg/currentdrop)及 [Steam 公告](https://store.steampowered.com/news/app/322330)
- [饥荒维基的直播掉落记录](https://dontstarve.huijiwiki.com/wiki/直播掉落)提供历史日期、绑定说明和 30 / 90 / 180 分钟累计门槛
- [B 站分区列表](https://api.live.bilibili.com/room/v1/Area/getList)中饥荒为 6 / 218。房间状态取自 B 站 room/v1/Room/get_info，接口可用性可能变化。
