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
  lith search <检索式>                        综合检索（法条 + 权威案例 + 裁判文书，串行请求）

  lith doc  search  <检索式> [选项]           文书检索（加 --type 切到权威案例库）
            show    <文书>   [选项]           打开文书（案号 / pkg/rid / case/<id> / 32位doc_id / 网页URL）
            related <文书>   [选项]           相关文书（同批、共引法条、上诉关联）
            similar (--text|--file|-) [选项]  长文本或上传文件类案检索
            stats   [<检索式>] [选项]         亿级毫秒分面分布、高频法条榜、高频法院榜

  lith law  search  <检索式> [选项]           条文检索（--whole 切到整部法规；--list-filters 查筛选项）
            show    <法规> [条号] [选项]      给条号读条文；不给条号读整部法规（--toc / --blocks / --full）
            history <法规> <条号> [选项]      条文历次修订沿革（--diff 逐版对比）
            docs    <法规> <条号> [选项]      法条反查引用文书（--role applied|other，--lineage 跨版本）
            related <法规> <条号> [选项]      法条共引网络（常一起被适用的条文与提升度）
            stats   <条文>... [选项]          1条：适用文书分布；2–3条：逐年适用趋势对比

  lith auth login | logout | status           认证管理（北航/北师大校园网免登录；校外 OAuth / 访问码）
  lith help syntax | agent                    检索语法速查与 Agent 调用规范
  lith api  <GET|POST> <路径> [选项]          直通服务端接口

全局输出选项（任意子命令可用）：
  --json                  完整结构化 JSON 输出
  --json=<f1,f2,...>      按字段投影 JSON（必须用等号，不吞位置参数）
  --fields <f1,f2,...>    按字段投影 JSON（支持点路径，如 cites.law_key,cites.art）
  --jsonl                 列表结果每条一行 JSON（无外层包装）
  --raw                   单标量或单列标量去引号纯文本输出
  --list-fields           列出当前子命令全部可用字段（不发网络请求）
  --plain                 强制紧凑纯文本模式
  --max-chars <N>         设置非终端输出字数预算（默认 8000）
  --no-truncate           关闭非终端自动截断
  --strict                严格模式（例如案例库遇到文书专用筛选时直接报错）
  --api-base <URL>        覆盖服务端地址（默认 https://lithica.kawaro.space，环境变量 LITH_API_BASE）
  --api-prefix <前缀>     接口路径前缀（默认 /api；直连本机 lithica-server 可传空串 ""）

说明：本工具 `lith` 为面向外部用户与 Agent 的纯 HTTP 轻量客户端；
仓库内直读本地硬盘索引的开发工具已更名为 `lith-local`。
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

3. 八段结构限定（刻律核心优势）
  可用段名：首部: 诉辩: 原审: 查明: 本院认为: 主文: 尾部: 附录:
  示例：    本院认为:"砍头息" 查明:银行流水 主文:驳回

4. 法条精准引用（区分“法院适用”与“仅提及”）
  @@法规#条号   法院实际适用（“本院认为/主文”依据）： @@刑法#133之1  @@民法典#577
  @法规#条号    全文提及（含当事人主张）：             @合同法#107
  仅法规名：    @@劳动合同法                           （不限条号）

5. 十一维毫秒分面与元信息筛选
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
  - 非 TTY 环境默认输出紧凑纯文本并按 8,000 字预算自动截断，末尾附精确续读命令。
  - 需要结构化字段时直接用 `--json=f1,f2` 或 `--fields f1,f2`：
      lith doc search '本院认为:"砍头息"' -n 5 --json=pkg,rid,case_no,court,judge_date,web_url
    列表简写保留精简外层 `{"total": N, "hits": [...]}`；需无包装逐行流用 `--jsonl`。
  - 读取文书特定段落正文，配合 `--raw` 直接拿纯文本：
      lith doc show 2019/7082777 --sec 本院认为,主文 --fields selected_text --raw
  - 用 `--list-fields` 可零网络开销查询任意子命令全部可用字段。

2. 典型研究工作流（克制并发，优先切片）
  - 严禁同时并发多个重查询（服务端全站共享 4 个重查询槽位，单身份重查询默认 30 次/分钟）。
  - 找案：先 `lith doc stats '<检索式>' --by year,level,cites` 摸清全库分布与核心法条，再 `lith doc search` 取 Top N。
  - 读案：先 `lith doc show <案号>`（非 TTY 默认 `--brief`：元信息+八段字数+本院认为+主文+引用法条版本），
          再按需 `--sec 查明`、`--para 0..10` 或 `--chars 4000..8000` 续读。
  - 查法：先 `lith law show 刑法 133之1 --at <裁判日>` 核对案发/裁判当时有效文本，
          再 `lith law history 刑法 133之1 --diff` 看历次修订，
          用 `lith law related <法规> <条号>` 挖高频配套司法解释。
  - 引证：始终在回复中附上 `web_url`（如 https://lithica.kawaro.space/doc/2019/7082777），方便人工核对。

3. 统一退出码（0–7）
  0 成功
  1 客户端内部错误
  2 参数/语法/未知字段/--strict 错误（请按 stderr 提示修正命令）
  3 未认证或凭证已失效（提示用户运行 `lith auth login`）
  4 目标不存在（案号/rid/case_id/法规版本不存在）
  5 存在歧义（例如案号命中多篇文书，请根据候选列表改用 `<pkg>/<rid>` 精确打开）
  6 限流或服务繁忙（HTTP 429/502/503/504，等待 retry_after 后重试）
  7 网络或连接异常
"#;
