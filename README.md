# lith — 刻律 Lithica 命令行工具

`lith` 是中文法律数据库 [刻律 Lithica](https://lithica.kawaro.space) 的纯 Rust 轻量命令行客户端（支持 macOS / Linux / Windows，单文件零依赖），覆盖 1.02 亿篇裁判文书、130 万条历代法规条文、整部法规、权威案例库与法条共引网络。

## 一键安装

### macOS（Apple Silicon / Intel）与 Linux（x86_64）

```bash
# 国内直连（推荐）
curl -fsSL https://lithica.kawaro.space/lith/install.sh | bash

# 或从 GitHub Releases 安装
curl -fsSL https://github.com/KawaroX/lith/releases/latest/download/install.sh | bash
```

### Windows（PowerShell，x86_64）

```powershell
# 国内直连（推荐）
irm https://lithica.kawaro.space/lith/install.ps1 | iex

# 或从 GitHub Releases 安装
irm https://github.com/KawaroX/lith/releases/latest/download/install.ps1 | iex
```

## 登录与访问规则

- **北航、北师大校园网**：免登录直接使用，运行 `lith auth status` 确认连通即可。
- **校外网络**：需个人访问码（可在 [https://lithica.kawaro.space/apply](https://lithica.kawaro.space/apply) 申请），运行以下命令登录：

```bash
lith auth login            # 浏览器 OAuth PKCE 登录
lith auth login --device   # SSH / 无浏览器环境使用设备码登录
lith auth login --code <访问码>  # 非交互直连登录
lith auth status           # 查看当前认证状态与库规模
```

## 常用命令示例

```bash
# 综合检索（法条 + 权威案例 + 裁判文书）
lith search 砍头息

# 文书检索（八段结构限定、审级分面、字段投影 JSON）
lith doc search '本院认为:"砍头息" 审级:高级' -n 5
lith doc search '本院认为:"砍头息" 审级:高级' -n 5 --json=pkg,rid,case_no,court,judge_date,web_url

# 打开文书（接受案号、pkg/rid、case/<编号>、32 位文书网编号或网页 URL）
lith doc show '（2020）桂民申6635号' --sec 本院认为,主文
lith doc show 2020/10981651 --sec 本院认为 --fields selected_text --raw
lith doc show 2020/10981651 --cites

# 权威案例库检索
lith doc search 醉酒驾驶 --type 指导性案例 --counts
lith doc show case/指导案例271号

# 亿级毫秒分面分布与高频榜单
lith doc stats '本院认为:"砍头息"' --by year,level,prov
lith doc stats '案由:民间借贷纠纷' --by cites
lith doc stats '案由:民间借贷纠纷' --by courts

# 法规条文、历史版本回溯、整部目录与历次修订对比
lith law show 刑法 133之1 --at 2012-01-01
lith law show 民法典 --toc
lith law history 刑法 133之1 --diff

# 法条共引网络与多条逐年适用趋势对比
lith law related 民法典 577
lith law stats 民法典 577 584 合同法 107

# 检索语法速查与 Agent 调用规范
lith help syntax
lith help agent
```
