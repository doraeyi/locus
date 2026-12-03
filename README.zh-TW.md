<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/logo-dark.svg">
    <img src=".github/assets/logo.svg" alt="Locus" width="360">
  </picture>
</p>

<p align="center"><b>Windows 上不卡頓的資料庫工具。</b><br>GPU 繪製、Rust 撰寫、一個小小的執行檔。</p>

<p align="center">
  <a href="../../releases"><img alt="Release" src="https://img.shields.io/github/v/release/sao-coding/locus?include_prereleases"></a>
  <a href="../../actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/sao-coding/locus/ci.yml?branch=main&label=CI"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4">
  <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
</p>

<p align="center">
  <a href="../../releases/latest"><b>下載</b></a> ·
  <a href="#功能">功能</a> ·
  <a href="#常見問題">常見問題</a> ·
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/hero-dark.gif">
    <img src=".github/assets/screenshots/hero-light.gif" alt="串流載入 30 萬筆資料，再用 Ctrl+2、Ctrl+3、Ctrl+1 在三個 Space 之間切換" width="900">
  </picture>
  <br>
  <sub>30 萬筆資料串流進來，再用 <code>Ctrl+1…3</code> 切換 Space。每個 Space 有自己的連線、分頁和結果。</sub>
</p>

- **不會卡住。** 查詢還在跑，結果就已經串流進表格。查詢很慢或資料表很大，都不會影響打字、捲動或切換分頁；按下取消，伺服器上的查詢就真的停止。
- **正式環境預設上鎖。** 標成 Production 的連線預設唯讀。要寫入得限時解鎖，每一筆寫入的指令都要各自確認，並留下稽核紀錄。
- **一個視窗搞定。** Space、垂直分頁、分割窗格，其餘功能交給指令面板。

## 下載

到 [Releases](../../releases/latest) 下載最新版。三種都需要 64 位元的 Windows 10 或 11。

| 檔案 | |
|---|---|
| `locus-<版本>-windows-x64-setup.exe` | 安裝程式。裝在目前使用者底下、不需要系統管理員權限，會建立開始功能表捷徑和解除安裝程式。 |
| `locus-<版本>-windows-x64-portable.zip` | 可攜版。解壓縮到任何位置後執行 `locus.exe`；`sidecar.exe` 要放在同一個資料夾。 |
| `locus-<版本>-windows-x64.exe` | 單一檔案、不用安裝。第一次使用時會解壓出輔助程式，有些防毒軟體會因此攔截；遇到時請改用另外兩種。 |

執行檔尚未簽章，第一次執行時 SmartScreen 可能會警告。

<details>
<summary>驗證下載的檔案</summary>

```powershell
# 與 release 頁面上的 .sha256 比對
Get-FileHash .\locus-<版本>-windows-x64.exe -Algorithm SHA256

# 用 GitHub CLI 驗證建置來源
gh attestation verify .\locus-<版本>-windows-x64.exe --repo sao-coding/locus

# minisign 簽章（公鑰也在 repo 的 minisign.pub）
minisign -Vm .\locus-<版本>-windows-x64.exe -P RWRDNREpYa8EZ59rUGsAnTVNIMjNfUWhciyq6SgS2MpNZvMGj0yVAZ0s
```

</details>

## 支援的資料庫

| 資料庫 | 連線方式 |
|---|---|
| MySQL / MariaDB | 內建（Rust） |
| PostgreSQL | 內建（Rust） |
| SQLite | 內建（Rust），直接開啟檔案 |
| Redis | 內建（Rust），附 key 瀏覽器和指令視窗 |
| Oracle | 附帶的輔助程式，純 Go 的 [go-ora](https://github.com/sijms/go-ora) 驅動 |
| SQL Server | 附帶的輔助程式，純 Go 的 [go-mssqldb](https://github.com/microsoft/go-mssqldb) 驅動 |

不用另外安裝任何東西：Oracle 和 SQL Server 透過每個版本都附帶的 `sidecar.exe` 連線。

## 功能

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/spaces-dark.png">
        <img src=".github/assets/screenshots/spaces-light.png" alt="Space 選項：名稱、顏色與圖示">
      </picture>
      <p align="center"><b>Space</b><br><sub>每個 Space 有自己的顏色和圖示</sub></p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/prod-dark.png">
        <img src=".github/assets/screenshots/prod-light.png" alt="Production 連線在解鎖前會攔截寫入">
      </picture>
      <p align="center"><b>Production 防護</b><br><sub>解鎖之前，寫入一律攔下</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/diagram-dark.png">
        <img src=".github/assets/screenshots/diagram-light.png" alt="依外鍵畫出的資料表關聯圖">
      </picture>
      <p align="center"><b>關聯圖</b><br><sub>依外鍵畫出，點一下連線就插入 JOIN</sub></p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshots/palette-dark.png">
        <img src=".github/assets/screenshots/palette-light.png" alt="指令面板搜尋指令、分頁、資料表與歷史">
      </picture>
      <p align="center"><b>指令面板</b><br><sub><code>Ctrl+K</code> 搜尋指令、分頁、資料表和歷史</sub></p>
    </td>
  </tr>
</table>

**工作區**
- Space：把連線和分頁分組，每個 Space 有自己的顏色和圖示
- 垂直分頁；工作區最多分成 4 格（`Ctrl+Shift+M` 暫時放大其中一格）
- 指令面板、查詢歷史、亮色 / 暗色 / 跟隨系統主題、English、简体中文與繁體中文

**查詢**
- SQL 編輯器：語法上色、尋找 / 取代、格式化、補全，並依外鍵建議 JOIN
- 查詢參數、已儲存的查詢與程式碼片段
- 自動 commit 或手動交易（Commit / Rollback）
- 執行計畫

**結果**
- 串流表格、伺服器端取消、篩選、選取統計
- 沿著外鍵跳到被參照的資料列
- 直接編輯儲存格，變更在交易中套用
- 值檢視器：文字、JSON 樹、十六進位、圖片

**物件**
- 物件樹：可分頁、伺服器端搜尋
- 資料表結構分頁、關聯圖
- 預存程序、函式、觸發器與 Oracle package 的原始碼與編譯

**連線與安全**
- SSH 通道；密碼存在 Windows 認證管理員
- Production 保護：預設唯讀、限時解鎖、稽核日誌

**匯入與匯出**
- 匯入 CSV 與 Excel
- 匯出 CSV、xlsx、JSON、SQL INSERT、Markdown、HTML，也能從伺服器串流匯出完整結果

**AI 工具（MCP）**
- 內建 MCP 伺服器，只監聽 `127.0.0.1`，給 Claude Code、Cursor 等用戶端使用（預設關閉，需要權杖）；
  每個連線可設關閉／唯讀／讀寫，Production 的寫入會先問你。見 [docs/mcp.md](docs/mcp.md)

**管理**
- 伺服器活動：session 列表、終止查詢、伺服器變數
- Redis：key 瀏覽器、各型別的檢視器、指令視窗

## 效能

<p align="center">
  <img src=".github/assets/compare-load.gif" alt="Locus（左）與 DBeaver（右）載入 100 萬筆資料" width="900">
</p>

用 `SELECT *` 載入一張 100 萬筆、12 欄的資料表，左邊是 Locus，右邊是 DBeaver 26.0.5。Locus 在資料還在送來的時候就顯示，並且可以隨時停止查詢；GIF 是即時速度。

| | Locus | DBeaver |
|---|---|---|
| 載入 100 萬筆 | 1.5 到 1.7 秒（3 次） | 2.9 秒（1 次；第二次因驅動程式錯誤失敗） |
| 閒置時記憶體 | 約 100 MB | 約 340 MB |
| 載入完成後記憶體 | 約 360 MB | 約 1.3 GB（高峰 1.4 GB） |
| 關閉結果後記憶體 | 幾秒內降到約 107 MB | 約 1.37 GB，沒有釋放 |

Locus 也不是每種情況都比較快：10 萬筆的結果兩邊都在一秒內完成。

<details>
<summary>量測方式</summary>

Intel Core i5-14400F、15.8 GB RAM、Windows 11、MariaDB 11.8.5 與程式在同一台機器上（127.0.0.1、不加密）。Locus 是 release 版、關閉每個分頁的列數上限（設定裡另有一個 100 萬列的記憶體上限仍然有效；這張表剛好是 100 萬列）。DBeaver 用預設的 1 GB heap，並把 fetch size 從預設的 200 調到 1,000,000，讓它一次全部載入。記憶體是程序的私有記憶體，大約每秒取樣一次。兩個程式是在不同時間量的，DBeaver 只量了一次，所以請把 DBeaver 那一欄當成一次觀察，不是基準測試。

</details>

## 快捷鍵

| 按鍵 | 動作 |
|---|---|
| `Ctrl+K` / `Ctrl+Shift+P` | 指令面板 |
| `Ctrl+Enter` / `Ctrl+Shift+Enter` | 執行游標所在的語句 / 整個腳本 |
| `Ctrl+E` | 顯示游標所在語句的執行計畫 |
| `Ctrl+S` | 儲存查詢 |
| `Ctrl+T` / `Ctrl+W` | 新增分頁 / 關閉分頁 |
| `Ctrl+\` / `Ctrl+Shift+\` | 向右分割 / 向下分割 |
| `Ctrl+Shift+M` | 暫時放大目前的窗格 |
| `Ctrl+1…9` | 切換 Space |
| `Ctrl+B` / `Ctrl+J` | 側欄 / 右側面板 |
| `Ctrl+Shift+E` | 匯出結果 |
| `Ctrl+,` | 設定 |

完整清單在設定頁。要改快捷鍵，請編輯 `%APPDATA%\Locus\keymap.json`，說明見 [docs/keymap.md](docs/keymap.md)。

## 常見問題

**在 Production 連線上，`SELECT` 還有可能改到資料嗎？** 防護是依語句文字判斷的，看不到 `SELECT` 呼叫的函式實際做了什麼。已知有副作用的內建函式（`nextval`、`pg_terminate_backend`、`GET_LOCK` ……）會被當成寫入；你自己寫的函式不會。

**更新怎麼運作？** Locus 大約每天向 GitHub 查一次有沒有新版本，有的話顯示在狀態列。新版本會在背景下載，只有在你選擇「重新啟動並更新」、而且 minisign 簽章符合 `minisign.pub` 時才會安裝。每份 Locus 都用原本的安裝方式更新：安裝版執行新的安裝程式，zip 可攜版替換 `locus.exe` 和 `sidecar.exe`，單一檔案版替換自己。用 Scoop 安裝的話交給 `scoop update`。兩者都可以在「設定 › 關於」關閉。

**怎麼重設或完全移除？** 可攜版刪除它的 `data` 資料夾就好。其他情況下，設定、連線和歷史都在 `%APPDATA%\Locus`；`%LOCALAPPDATA%\Locus` 放的是下載的更新，以及單一檔案版解壓縮出來的輔助程式。兩個資料夾都刪掉就好。

**可以把所有資料都放在程式旁邊嗎？** 可以，這就是可攜模式。zip 版在 `locus.exe` 旁邊附有一個 `data` 資料夾，只要它存在，Locus 寫入的所有內容（設定、連線、歷史、記錄檔、下載的更新）都會放進去，而不是 AppData。更新不會動它。想讓單一檔案版變成可攜版，在它旁邊建立一個空的 `data` 資料夾即可。安裝版和 Scoop 一律使用 AppData。

- 儲存的密碼不會寫進檔案，而是留在儲存它們的那台電腦的 Windows 認證管理員中。把可攜資料夾複製到另一台電腦後，需要重新輸入密碼。
- `data` 資料夾必須可寫入。如果不行（例如位於 Program Files 底下），Locus 啟動時會提示，並在你搬移資料夾之前改用 AppData。
- Locus 不會自動複製現有資料。要帶過去，先結束 Locus，再把 `%APPDATA%\Locus` 裡的內容複製到 `data`。詳見 [docs/configuration.md](docs/configuration.md)。

**我的密碼會被傳到哪裡嗎？** 不會。見[隱私](#隱私)。

## 隱私

Locus 沒有遙測、沒有帳號。除了你設定的資料庫、SSH 主機和 Git 遠端，它自己唯一的網路請求是每天向 GitHub 檢查更新，只送出 `User-Agent: Locus/<版本>`，而且可以關閉。選用的 MCP 伺服器（預設關閉）只監聽 127.0.0.1。密碼存進 Windows 認證管理員，不會寫進檔案。查詢歷史和稽核日誌留在你電腦的 `%APPDATA%\Locus`，結果資料不會被寫在那裡。

## 參與貢獻

歡迎回報問題和送 pull request。開 [issue](../../issues/new/choose) 時，請寫明連線的資料庫與版本，以及你做了什麼。不要貼密碼或連線字串。資安問題請看 [SECURITY.md](SECURITY.md)，不要開公開 issue。

### 從原始碼建置

需要 Windows、較新的 stable Rust，以及 Go（Oracle / SQL Server 輔助程式用）。

```powershell
.\sidecar\build.ps1                # sidecar\bin\sidecar.exe
cargo build --release -p app       # target\release\locus.exe（使用 sidecar\bin\sidecar.exe）
cargo build --release -p app --features embed-sidecar   # 單一檔案版，內建 sidecar
cargo test --workspace --lib --bins
```

不要重新產生 `Cargo.lock`：`gpui-kit` 是某個時間點的快照，重新解析版本會讓建置失敗。詳見 [CONTRIBUTING.md](CONTRIBUTING.md)；設定檔與環境變數請見 [docs/configuration.md](docs/configuration.md)，原始碼的地圖在 [docs/README.md](docs/README.md)。

## 致謝

- [GPUI](https://www.gpui.rs/)（Zed Industries）與 Longbridge 的 `gpui-fast`、`gpui-kit`：介面
- [Arc](https://arc.net)：Space 與垂直分頁的設計靈感
- [DBeaver](https://dbeaver.io)、[DataGrip](https://www.jetbrains.com/datagrip/)、[TablePlus](https://tableplus.com)：查詢參數、JOIN 自動完成與結構分頁的做法
- Zed 的 `zlog`：記錄器的架構

Locus 使用或參考的每個專案、各參考了什麼，都列在 [ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md)。所有內含元件的授權見 [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)。

## 授權

[AGPL-3.0](LICENSE)
