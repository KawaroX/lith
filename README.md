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
- **每日用量**：每个身份每天最多打开全文 2,000 篇、检索 2,000 次，北京时间 0 点清零；`lith auth status` 显示当天用量。
- **校外网络**：需个人访问码（可在 [https://lithica.kawaro.space/apply](https://lithica.kawaro.space/apply) 申请），运行以下命令登录：

```bash
lith auth login            # 浏览器 OAuth PKCE 登录
lith auth login --device   # SSH / 无浏览器环境使用设备码登录
lith auth login --code <访问码>  # 非交互直连登录
lith auth status           # 查看当前认证状态与库规模
```

## 三种输出

- **在终端里运行**：给人读。标题、灰色的元信息、首行缩进的正文、对齐的列表和表格；文书抬头居中、署名靠右；默认直接输出，长文书可加 `--pager` 用分页器（`less`）阅读，空格翻页、`q` 退出。设置 `NO_COLOR` 可关闭颜色。
- **输出被管道或程序读取**（如 Claude Code、Codex 调用）：紧凑的 Markdown，没有装饰符号和对齐用的空格，默认最多 8,000 字，超出时在末尾给出接着读的命令。在终端里也想要这种格式时加 `--plain`；管道里也想要终端排版时加 `--pretty`。
- **`--json`**：完整的结构化数据，供程序分析；`--json=字段1,字段2` 或 `--fields` 只取部分字段，`--jsonl` 每条一行。

## 常用命令示例

```bash
# 综合检索（裁判文书、权威案例、法规与条文按相关程度统一排序；lith more 看下一页）
lith search 砍头息

# 文书检索（限定文书的某一段、按审级筛选、只取部分字段的 JSON）
lith doc search '本院认为:"砍头息" 审级:高级' -n 5
lith doc search '本院认为:"砍头息" 审级:高级' -n 5 --json=pkg,rid,case_no,court,judge_date,web_url

# 打开文书（接受案号、检索结果里的「包/编号」、case/<编号>、32 位文书网编号或网页 URL）
lith doc show '（2020）桂民申6635号' --sec 本院认为,主文
lith doc show '（2020）桂民申6635号' --sec 本院认为 --fields selected_text --raw
lith doc show '（2020）桂民申6635号' --cites

# 随机抽样：从全部命中里等概率抽取，同一种子总是同一批
lith doc search 砍头息 --sort random --seed 7 -n 50

# 按编号打开上一次列出的结果；看下一页
lith doc search 砍头息 --sort date_desc
lith doc show 3                    # 第 3 条
lith doc show 1-5                  # 一次打开几条（最多 10 条），也可以写 1,3,5
lith more                          # 下一页，检索式和选项不变

# 权威案例库检索
lith doc search 醉酒驾驶 --type 指导性案例 --counts
lith doc show case/指导案例271号

# 命中文书的分布、交叉统计、两个检索式对比、高频法条与高频法院（都对全部命中计数）
lith doc stats '本院认为:"砍头息"' --by year,level,prov
lith doc stats '砍头息 日期:2024' --by month
lith doc stats 砍头息 --cross prov,year
lith doc stats 砍头息 --vs 套路贷 --by level,c1
lith doc stats '案由:民间借贷纠纷' --by cites
lith doc stats '案由:民间借贷纠纷' --by courts

# 法规条文、历史版本回溯、整部目录与历次修订对比
lith law show 刑法 133之1 --at 2012-01-01
lith law show 合同法 52            # 已废止的法规给出废止前最后施行的版本
lith law show 民法典 --toc
lith law history 刑法 133之1 --diff

# 常与某条一起引用的法条；多条法条逐年适用趋势对比
lith law related 民法典 577
lith law stats 民法典 577 584 合同法 107

# 检索语法速查与 Agent 调用规范
lith help syntax
lith help agent
```
