<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/logo-dark.svg">
    <img src=".github/assets/logo.svg" alt="Locus" width="360">
  </picture>
</p>

<p align="center"><b>Windows 上不卡顿的数据库工具。</b><br>GPU 渲染、Rust 编写、一个小巧的可执行文件。</p>

<p align="center">
  <a href="../../releases"><img alt="Release" src="https://img.shields.io/github/v/release/sao-coding/locus?include_prereleases"></a>
  <a href="../../actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/sao-coding/locus/ci.yml?branch=main&label=CI"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4">
  <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
</p>

<p align="center">
  <a href="../../releases/latest"><b>下载</b></a> ·
  <a href="#功能">功能</a> ·
  <a href="#常见问题">常见问题</a> ·
  <a href="README.md">English</a> ·
  <a href="README.zh-TW.md">繁體中文</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/hero-dark.gif">
    <img src=".github/assets/screenshots/hero-light.gif" alt="流式载入 30 万行数据，再用 Ctrl+2、Ctrl+3、Ctrl+1 在三个 Space 之间切换" width="900">
  </picture>
  <br>
  <sub>30 万行数据流式载入，再用 <code>Ctrl+1…3</code> 切换 Space。每个 Space 有自己的连接、标签页和结果。</sub>
</p>

- **不会卡住。** 查询还在运行，结果就已经流式显示在表格里。查询很慢或数据表很大，都不会影响打字、滚动或切换标签页；点击取消，服务器上的查询就真正停止。
- **生产环境默认上锁。** 标记为 Production 的连接默认只读。要写入必须限时解锁，每一条写入语句都要单独确认，并留下审计日志。
- **一个窗口搞定。** Space、垂直标签页、分屏窗格，其余功能交给命令面板。

## 下载

到 [Releases](../../releases/latest) 下载最新版。三种都需要 64 位的 Windows 10 或 11。

| 文件 | |
|---|---|
| `locus-<版本>-windows-x64-setup.exe` | 安装程序。安装在当前用户下、不需要管理员权限，会创建开始菜单快捷方式和卸载程序。 |
| `locus-<版本>-windows-x64-portable.zip` | 便携版。解压到任意位置后运行 `locus.exe`；`sidecar.exe` 要放在同一个文件夹。 |
| `locus-<版本>-windows-x64.exe` | 单个文件、无需安装。首次使用时会解压出辅助程序，部分杀毒软件会因此拦截；遇到时请改用另外两种。 |

可执行文件尚未签名，第一次运行时 SmartScreen 可能会警告。

<details>
<summary>验证下载的文件</summary>

```powershell
# 与 release 页面上的 .sha256 比对
Get-FileHash .\locus-<版本>-windows-x64.exe -Algorithm SHA256

# 用 GitHub CLI 验证构建来源
gh attestation verify .\locus-<版本>-windows-x64.exe --repo sao-coding/locus

# minisign 签名（公钥也在仓库的 minisign.pub）
minisign -Vm .\locus-<版本>-windows-x64.exe -P RWRDNREpYa8EZ59rUGsAnTVNIMjNfUWhciyq6SgS2MpNZvMGj0yVAZ0s
```

</details>

## 支持的数据库

| 数据库 | 连接方式 |
|---|---|
| MySQL / MariaDB | 内置（Rust） |
| PostgreSQL | 内置（Rust） |
| SQLite | 内置（Rust），直接打开文件 |
| Redis | 内置（Rust），附 key 浏览器和命令窗口 |
| Oracle | 随附的辅助程序，纯 Go 的 [go-ora](https://github.com/sijms/go-ora) 驱动 |
| SQL Server | 随附的辅助程序，纯 Go 的 [go-mssqldb](https://github.com/microsoft/go-mssqldb) 驱动 |

不用另外安装任何东西：Oracle 和 SQL Server 通过每个版本都随附的 `sidecar.exe` 连接。

## 功能

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/spaces-dark.png">
        <img src=".github/assets/screenshots/spaces-light.png" alt="Space 选项：名称、颜色与图标">
      </picture>
      <p align="center"><b>Space</b><br><sub>每个 Space 有自己的颜色和图标</sub></p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/prod-dark.png">
        <img src=".github/assets/screenshots/prod-light.png" alt="Production 连接在解锁前会拦截写入">
      </picture>
      <p align="center"><b>Production 保护</b><br><sub>解锁之前，写入一律拦下</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/diagram-dark.png">
        <img src=".github/assets/screenshots/diagram-light.png" alt="根据外键画出的数据表关系图">
      </picture>
      <p align="center"><b>关系图</b><br><sub>根据外键画出，点一下连线就插入 JOIN</sub></p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/palette-dark.png">
        <img src=".github/assets/screenshots/palette-light.png" alt="命令面板搜索命令、标签页、数据表与历史">
      </picture>
      <p align="center"><b>命令面板</b><br><sub><code>Ctrl+K</code> 搜索命令、标签页、数据表和历史</sub></p>
    </td>
  </tr>
</table>

**工作区**
- Space：把连接和标签页分组，每个 Space 有自己的颜色和图标
- 垂直标签页；工作区最多分成 4 格（`Ctrl+Shift+M` 临时放大其中一格）
- 命令面板、查询历史、浅色 / 深色 / 跟随系统主题、English、简体中文与繁體中文

**查询**
- SQL 编辑器：语法高亮、查找 / 替换、格式化、补全，并根据外键建议 JOIN
- 查询参数、已保存的查询与代码片段
- 自动提交或手动事务（Commit / Rollback）
- 执行计划

**结果**
- 流式表格、服务器端取消、筛选、选区统计
- 沿着外键跳转到被引用的数据行
- 直接编辑单元格，更改在事务中应用
- 值查看器：文本、JSON 树、十六进制、图片

**对象**
- 对象树：支持分页、服务器端搜索
- 表结构标签页、关系图
- 存储过程、函数、触发器与 Oracle package 的源码与编译

**连接与安全**
- SSH 隧道；密码保存在 Windows 凭据管理器
- Production 保护：默认只读、限时解锁、审计日志

**导入与导出**
- 导入 CSV 与 Excel
- 导出 CSV、xlsx、JSON、SQL INSERT、Markdown、HTML，也能从服务器流式导出完整结果

**AI 工具（MCP）**
- 内置 MCP 服务器，只监听 `127.0.0.1`，供 Claude Code、Cursor 等客户端使用（默认关闭，需要令牌）；
  每个连接可设关闭／只读／读写，Production 的写入会先问你。见 [docs/mcp.md](docs/mcp.md)

**管理**
- 服务器活动：会话列表、终止查询、服务器变量
- Redis：key 浏览器、各类型的查看器、命令窗口

## 性能

<p align="center">
  <img src=".github/assets/compare-load.gif" alt="Locus（左）与 DBeaver（右）载入 100 万行数据" width="900">
</p>

用 `SELECT *` 载入一张 100 万行、12 列的数据表，左边是 Locus，右边是 DBeaver 26.0.5。Locus 在数据还在传输时就开始显示，并且可以随时停止查询；GIF 是实时速度。

| | Locus | DBeaver |
|---|---|---|
| 载入 100 万行 | 1.5 到 1.7 秒（3 次） | 2.9 秒（1 次；第二次因驱动程序错误失败） |
| 空闲时内存 | 约 100 MB | 约 340 MB |
| 载入完成后内存 | 约 360 MB | 约 1.3 GB（峰值 1.4 GB） |
| 关闭结果后内存 | 几秒内降到约 107 MB | 约 1.37 GB，没有释放 |

Locus 也不是每种情况都更快：10 万行的结果两边都在一秒内完成。

<details>
<summary>测量方式</summary>

Intel Core i5-14400F、15.8 GB 内存、Windows 11、MariaDB 11.8.5 与程序在同一台机器上（127.0.0.1、不加密）。Locus 是 release 版，关闭了每个标签页的行数上限（设置里另有一个 100 万行的内存上限仍然有效；这张表正好是 100 万行）。DBeaver 使用默认的 1 GB 堆内存，并把 fetch size 从默认的 200 调到 1,000,000，让它一次全部载入。内存是进程的私有内存，大约每秒采样一次。两个程序是在不同时间测的，DBeaver 只测了一次，所以请把 DBeaver 那一列当作一次观察，而不是基准测试。

</details>

## 快捷键

| 按键 | 操作 |
|---|---|
| `Ctrl+K` / `Ctrl+Shift+P` | 命令面板 |
| `Ctrl+Enter` / `Ctrl+Shift+Enter` | 执行光标所在的语句 / 整个脚本 |
| `Ctrl+E` | 显示光标所在语句的执行计划 |
| `Ctrl+S` | 保存查询 |
| `Ctrl+T` / `Ctrl+W` | 新建标签页 / 关闭标签页 |
| `Ctrl+\` / `Ctrl+Shift+\` | 向右分屏 / 向下分屏 |
| `Ctrl+Shift+M` | 临时放大当前窗格 |
| `Ctrl+1…9` | 切换 Space |
| `Ctrl+B` / `Ctrl+J` | 侧边栏 / 右侧面板 |
| `Ctrl+Shift+E` | 导出结果 |
| `Ctrl+,` | 设置 |

完整列表在设置页。要修改快捷键，请编辑 `%APPDATA%\Locus\keymap.json`，说明见 [docs/keymap.md](docs/keymap.md)。

## 常见问题

**在 Production 连接上，`SELECT` 还可能修改数据吗？** 防护是根据语句文本判断的，看不到 `SELECT` 调用的函数实际做了什么。已知有副作用的内置函数（`nextval`、`pg_terminate_backend`、`GET_LOCK` ……）会被当作写入；你自己写的函数不会。

**更新是怎么进行的？** Locus 大约每天向 GitHub 查一次有没有新版本，有的话显示在状态栏。新版本会在后台下载，只有在你选择“重新启动并更新”、并且 minisign 签名与 `minisign.pub` 一致时才会安装。每份 Locus 都按原来的安装方式更新：安装版运行新的安装程序，zip 便携版替换 `locus.exe` 和 `sidecar.exe`，单文件版替换自身。用 Scoop 安装的话交给 `scoop update`。两者都可以在“设置 › 关于”关闭。

**怎么重置或完全移除？** 便携版删除它的 `data` 文件夹即可。其他情况下，设置、连接和历史都在 `%APPDATA%\Locus`；`%LOCALAPPDATA%\Locus` 存放下载的更新，以及单文件版解压出来的辅助程序。把两个文件夹都删掉即可。

**可以把所有数据都放在程序旁边吗？** 可以，这就是便携模式。zip 版在 `locus.exe` 旁边附带一个 `data` 文件夹，只要它存在，Locus 写入的所有内容（设置、连接、历史、日志、下载的更新）都会放进去，而不是 AppData。更新不会动它。想让单文件版变成便携版，在它旁边新建一个空的 `data` 文件夹即可。安装版和 Scoop 始终使用 AppData。

- 保存的密码不会写入文件，而是留在保存它们的那台电脑的 Windows 凭据管理器中。把便携文件夹复制到另一台电脑后，需要重新输入密码。
- `data` 文件夹必须可写入。如果不能（例如位于 Program Files 下），Locus 启动时会提示，并在你移动文件夹之前改用 AppData。
- Locus 不会自动复制已有数据。要带过去，先退出 Locus，再把 `%APPDATA%\Locus` 里的内容复制到 `data`。详见 [docs/configuration.md](docs/configuration.md)。

**我的密码会被发送到哪里吗？** 不会。见[隐私](#隐私)。

## 隐私

Locus 没有遥测、没有账号。除了你配置的数据库、SSH 主机和 Git 远程仓库，它自己唯一的网络请求是每天向 GitHub 检查更新，只发送 `User-Agent: Locus/<版本>`，并且可以关闭。可选的 MCP 服务器（默认关闭）只监听 127.0.0.1。密码保存到 Windows 凭据管理器，不会写入文件。查询历史和审计日志保存在你电脑的 `%APPDATA%\Locus`，结果数据不会写在那里。

## 参与贡献

欢迎反馈问题和提交 pull request。提交 [issue](../../issues/new/choose) 时，请写明连接的数据库与版本，以及你做了什么。不要贴密码或连接字符串。安全问题请看 [SECURITY.md](SECURITY.md)，不要提交公开 issue。

### 从源码构建

需要 Windows、较新的 stable Rust，以及 Go（Oracle / SQL Server 辅助程序用）。

```powershell
.\sidecar\build.ps1                # sidecar\bin\sidecar.exe
cargo build --release -p app       # target\release\locus.exe（使用 sidecar\bin\sidecar.exe）
cargo build --release -p app --features embed-sidecar   # 单文件版，内置 sidecar
cargo test --workspace --lib --bins
```

不要重新生成 `Cargo.lock`：`gpui-kit` 是某个时间点的快照，重新解析版本会导致构建失败。详见 [CONTRIBUTING.md](CONTRIBUTING.md)；设置文件和环境变量见 [docs/configuration.md](docs/configuration.md)，源码地图在 [docs/README.md](docs/README.md)。

## 致谢

- [GPUI](https://www.gpui.rs/)（Zed Industries）与 Longbridge 的 `gpui-fast`、`gpui-kit`：界面
- [Arc](https://arc.net)：Space 与垂直标签页的设计灵感
- [DBeaver](https://dbeaver.io)、[DataGrip](https://www.jetbrains.com/datagrip/)、[TablePlus](https://tableplus.com)：查询参数、JOIN 自动补全与结构标签页的做法
- Zed 的 `zlog`：日志记录器的架构

Locus 使用或参考的每个项目、各参考了什么，都列在 [ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md)。所有内含组件的许可证见 [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)。

## 许可证

[AGPL-3.0](LICENSE)
