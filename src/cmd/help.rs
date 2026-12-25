use crate::error::{LithError, Result};

pub fn run_help(topic: Option<&str>) -> Result<String> {
    match topic.map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("overview") => Ok(OVERVIEW_HELP.to_string()),
        Some("syntax") => Ok(SYNTAX_HELP.to_string()),
        Some("agent") => Ok(AGENT_HELP.to_string()),
        Some(other) => Err(LithError::Usage(format!(
            "未知的帮助主题“{other}”；可选：syntax、agent"
        ))),
    }
}

pub const OVERVIEW_HELP: &str = r#"lith — 刻律 Lithica 命令行工具（中文法律数据库）

用法：
  lith search <检索式>                        综合检索（文书、案例、法规与条文统一排序，--literal 按原文）

  lith doc  search  <检索式> [选项]           文书检索（加 --type 切到权威案例库）
            show    <文书>   [选项]           打开文书（案号 / pkg/rid / case/<id> / 32位doc_id / 网页URL）
            related <文书>   [选项]           相关文书（同案的原审、再审等）
            similar (--text|--file|-) [选项]  按一段案情或上传的文件找类案
            stats   [<检索式>] [选项]         命中文书的分布（--by，含按月）、交叉统计（--cross prov,year）、
                                              与另一检索式对比（--vs）、高频法条、高频法院

  lith law  search  <检索式> [选项]           条文检索（--whole 切到整部法规；--list-filters 查筛选项）
            show    <法规> [条号] [选项]      给条号读条文；不给条号读整部法规（--toc / --blocks / --full）
                                              法规已废止时给出废止前最后施行的版本
            history <法规> <条号> [选项]      条文历次修订沿革（--diff 逐版对比）
            docs    <法规> <条号> [选项]      法条反查引用文书（--role applied|other，--lineage 跨版本）
            related <法规> <条号> [选项]      常与这一条一起引用的法条
            stats   <条文>... [选项]          1条：适用文书分布；2–3条：逐年适用趋势对比

  lith more                                   上一次列表的下一页（检索式和选项不变）
  lith auth login | logout | status           登录管理（北航、北师大校园网内不需要登录）
  lith help syntax | agent                    检索语法速查与 Agent 调用规范
  lith api  <GET|POST> <路径> [选项]          直通服务端接口

按编号打开：
  列出结果后，`lith doc show 3` 打开第 3 条，`lith doc show 1-5` 或 `1,3,5` 一次打开几条（最多 10 条），
  其余选项照传（如 `lith doc show 3 --sec 本院认为`）。编号对应法条时按法条打开，`lith law show 3` 同样可用。
  在终端里每个窗口分开记，只记最近一次列表；设置 LITH_NO_HISTORY=1 不记。

三种输出：
  终端阅读    在终端里运行时：对齐、折行、颜色，直接输出；加 --pager 时内容超过一屏用分页器（less）显示
  文字        输出被管道或程序读取时：紧凑的 Markdown，默认最多 8,000 字，超出时给出接着读的命令
  JSON        加 --json 等选项时：完整的结构化数据，供程序分析

输出选项（任意子命令可用）：
  --json                  完整的 JSON
  --json=<f1,f2,...>      只取部分字段的 JSON（必须用等号）
  --fields <f1,f2,...>    同上，支持点路径，如 cites.law_key,cites.art
  --jsonl                 列表结果每条一行 JSON
  --raw                   单个值或单列值直接输出，不带引号
  --list-fields           列出当前子命令可用的字段（不发网络请求）
  --plain                 在终端里也输出文字（Markdown）
  --pretty                被管道读取时也按终端阅读排版（例如 `lith ... --pretty | less -R`）
  --pager                 内容超过一屏时用分页器（less）显示，空格翻页、q 退出
  --max-chars <N>         文字输出的字数上限（默认 8000）
  --no-truncate           文字输出不截断
  --strict                严格模式（例如案例库遇到文书专用筛选时直接报错）
  --api-base <URL>        覆盖服务端地址（默认 https://lithica.kawaro.space，环境变量 LITH_API_BASE）
  --api-prefix <前缀>     接口路径前缀（默认 /api；直连本机 lithica-server 可传空串 ""）

环境变量：
  NO_COLOR                设置后不输出颜色
  LITH_PAGER / PAGER      加 --pager 时使用的分页器（默认 less -FRX）
  LITH_TOKEN              访问令牌，优先于 `lith auth login` 保存的凭证
  LITH_NO_HISTORY         设为 1 时不记上一次的列表（按编号打开、lith more 不可用）
  LITH_CACHE_DIR          上一次列表的存放目录（默认系统缓存目录下的 lith）

说明：`lith` 是通过网络访问刻律服务的客户端；仓库里直接读本机索引的开发工具叫 `lith-local`。
"#;

pub const SYNTAX_HELP: &str = r#"刻律 Lithica 检索语法速查（适用于 `lith search`、`lith doc search`、`lith doc stats`）

1. 基础组合
  空格          AND（同时包含）：      民间借贷 砍头息
  |             OR（任一包含）：       砍头息 | 服务费
  -             NOT（排除）：          民间借贷 -信用卡
  "..."         精确短语：             "未实际出借"
  (...)         分组：                 (砍头息 | 预先扣除) 审级:高级

2. 位置与邻近
  /p            同段共现：             砍头息 /p 本金
  ~句           同句共现：             借款~句利息
  ~段           同段共现：             借款~段利息
  ~N            相距不超过 N 字：       违约金~30过高

3. 限定文书的某一段
  可用段名：首部: 诉辩: 原审: 查明: 本院认为: 主文: 尾部: 附录:
  示例：    本院认为:"砍头息" 查明:银行流水 主文:驳回

4. 法条精准引用（区分“法院适用”与“仅提及”）
  @@法规#条号   法院实际适用（“本院认为/主文”依据）： @@刑法#133之1  @@民法典#577
  @法规#条号    全文提及（含当事人主张）：             @合同法#107
  仅法规名：    @@劳动合同法                           （不限条号）

5. 筛选条件
  审级:         最高 | 高级 | 中级 | 基层 | 专门       例：审级:最高|高级
  地区:         省/市/区县前缀自动匹配                 例：地区:浙江  地区:北京
  地市: / 区县: 完整路径精确匹配                       例：地市:"浙江省|杭州市"
  程序:         一审 | 二审 | 再审 | 执行 …            例：程序:二审
  文书类型:     判决书 | 裁定书 | 调解书 …             例：文书类型:判决书
  案件类型:     民事 | 刑事 | 行政 | 赔偿 | 执行       例：案件类型:民事
  案由:         精确或层级案由                         例：案由:民间借贷纠纷
  法院:         全称或简称                             例：法院:北京一中院
  日期:         单年 / 年月 / 区间                     例：日期:2020..2023  日期:2021-01-01..

提示：
  - 法规检索（`lith law search`）仅支持短语、与、或、非、相距，日期请用 `--at YYYY-MM-DD`。
  - 权威案例库（`lith doc search --type ...`）只认词语；文书专用条件会被剥离并提示（加 `--strict` 报错）。
"#;

pub const AGENT_HELP: &str = r#"lith Agent 调用规范（面向 Claude Code / Codex / Antigravity Skill）

1. 输出与字段投影（无需调用 Python/jq 解析整包 JSON）
  - 输出不是终端时默认是紧凑的 Markdown：`#` 标题、`##` 小节、编号列表，没有颜色和对齐用的空格；
    最多 8,000 字，超出时末尾写明显示了多少字，并给出接着读的命令。
  - 需要结构化字段时直接用 `--json=f1,f2` 或 `--fields f1,f2`：
      lith doc search '本院认为:"砍头息"' -n 5 --json=pkg,rid,case_no,court,judge_date,web_url
    列表简写保留精简外层 `{"total": N, "hits": [...]}`；需无包装逐行流用 `--jsonl`。
  - 读取文书特定段落正文，配合 `--raw` 直接拿纯文本：
      lith doc show '（2020）桂民申6635号' --sec 本院认为,主文 --fields selected_text --raw
  - 文书编号写作 `包/编号`。经试用站访问时编号是 13 位编码（如 `2024/` 后接 13 位数字和小写字母），
    直接从检索结果里取用，不能自己推算。
  - 用 `--list-fields` 可零网络开销查询任意子命令全部可用字段。

2. 典型研究工作流（克制并发，优先切片）
  - 严禁同时并发多个重查询（服务端全站共享 4 个重查询槽位，单身份重查询默认 30 次/分钟）。
  - 试用站每个身份每天最多打开全文 2,000 篇、检索 2,000 次（北京时间 0 点清零），`lith auth status` 可查当天用量。
  - 按编号打开（`lith doc show 3`）和 `lith more` 依赖上一次的列表；没有终端的调用共用一份记录，
    同时运行多个任务时会互相覆盖，所以程序调用请直接用结果里的编号（`包/编号`、`case/…`）。
  - 找案：先 `lith doc stats '<检索式>' --by year,level,cites` 摸清全库分布与核心法条，再 `lith doc search` 取 Top N。
  - 统计：`--by month` 按月分布；`--cross prov,year` 两个维度交叉；`--vs '<另一检索式>'` 并排对比占比。
    这些都在服务端对全部命中计数，不受每次 50 条、每天 2,000 篇的限制。
  - 抽样：`lith doc search '<检索式>' --sort random --seed 7 -n 50` 从全部命中里等概率抽取；
    同一检索式、同一种子总是同一批，可用 `--offset` 或 `lith more` 续抽，换种子换一批。
  - 读案：先 `lith doc show <案号>`（输出不是终端时默认只给基本信息、本院认为、主文和引用法条），
          再按需 `--sec 查明`、`--para 0..10` 或 `--chars 4000..8000` 续读。
  - 查法：先 `lith law show 刑法 133之1 --at <裁判日>` 核对案发或裁判当时有效的文本
          （不给 --at 时取现行版本；法规已废止时取废止前最后施行的版本，并在输出里说明），
          再 `lith law history 刑法 133之1 --diff` 看历次修订，
          用 `lith law related <法规> <条号>` 挖高频配套司法解释。
  - 引证：始终在回复中附上结果里的 `web_url`，方便人工核对。

3. 统一退出码（0–7）
  0 成功
  1 客户端内部错误
  2 参数/语法/未知字段/--strict 错误（请按 stderr 提示修正命令）
  3 未认证或凭证已失效（提示用户运行 `lith auth login`）
  4 目标不存在（案号/rid/case_id/法规版本不存在）
  5 有歧义（例如一个案号对应多篇文书，请从列出的编号中选一篇打开）
  6 限流或服务繁忙（HTTP 429/502/503/504，等待 retry_after 后重试）
  7 网络或连接异常
"#;
