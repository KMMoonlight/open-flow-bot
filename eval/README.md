# Agent 文件任务评测

需要 Node.js 22+ 和 Rust。从仓库根目录运行以下命令。

```bash
cargo build --locked --manifest-path backend-rs/Cargo.toml --bin api --examples
node eval/run.mjs > /tmp/open-flow-bot-smoke.json
```

默认模式 `scripted-smoke` 在本机模拟流式模型响应。脚本预先知道答案和调用顺序，用来验证 API、模型适配器、工具执行、消息落库和评分。CI 运行这组检查。即使全部通过，也不能据此推断模型的任务成功率。

## 五个 Agent Loop 场景

从仓库根目录运行。这个套件使用 `node:sqlite` 只读查询临时库，建议使用 Node.js 22.13 或以上版本。可用 `EVAL_BIN_DIR` 指定包含 `api` 和 `executor` 的构建目录。

```bash
node eval/run.mjs --harness
node eval/run.mjs --harness --limit 1
```

CI 运行这组离线脚本。若需用真实模型执行同一组题，在配置好下文的模型环境和价格后运行 `node eval/run.mjs --harness --live`，可加 `--limit 1` 限定为首题。真实模型会产生请求并可能计费。`--stability` 使用独立故障脚本，须单独运行。

[场景和评分](harness.mjs)按顺序检查以下行为。

| 题目 | 结果检查 |
| --- | --- |
| `approved-plan` | 只读规划后由脚本确认，执行两步并取得两条已验证回执 |
| `long-task` | 主文件和六个分片按序读取，核对拼接结果与原始输入 |
| `multi-tool` | 写入转换结果，最后读回输出文件 |
| `recovery` | 第一次读取返回带等待时间的 503，检查同一操作的重试与交付 |
| `delegation` | 父任务发起委派，子任务有成功的读取回执，最终文件内容正确 |

套件使用 `protocol=2`，每回合最多 16 个模型步骤。模型可用文件工具和 `subagent`，临时 Bot 关闭工具审批，执行器前的白名单代理限定工作区和文件。由脚本代为确认计划，`plan_confirmations` 单独计数。`interventions` 是审批记录数，不衡量人工等待时间。按主任务及其子任务合计 token、费用和工具记录。未配置价格时费用为 `null`。

`false_completions` 统计结果未通过且末条助手回复含完成措辞的题目，采用关键词识别。`duplicate_effects` 统计同一题多于一次的成功写入。`repeated_calls` 统计同一回合曾成功访问同一目标后再发出的调用。`recovery_rate` 用故障注入后成功重试并通过的题数除以注入次数。未注入故障时为 `null`。每题既要通过文件评分也要通过场景检查。离线模式还要求无最终失败的工具回执。脚本成绩用于判断流程是否符合预期，真实模型的质量、延迟及费用应单独记录。

## 离线故障与恢复测试

```bash
node eval/run.mjs --stability 100
```

每一轮都使用同一个临时数据库和本地模拟模型，保持执行器运行。脚本先让模型接口返回 HTTP 504，检查当前回合是否失败并释放会话。下一题在文件修改已落盘且模型收到工具结果后，脚本停止自己创建的 API 进程，重新启动并恢复原回合。它会核对用量、工具调用次数、文件内容和草稿清理结果，最后发起一条新请求检查服务是否仍可用。

奇数轮模拟进程崩溃，偶数轮验证正常关闭。CI 默认运行两轮。此模式只使用测试目录和回环端口，不能与 `--live` 或 `--limit` 同用。模拟的 504 用来验证故障处理流程。长时间连接空闲、真实模型延迟和生产负载需要独立测试。

## 真实模型

若当前 shell 已配置后端的模型环境变量，显式加上 `--live` 才会发送真实请求。支持 `MODEL_PROVIDER=openai`、`anthropic` 或 `gemini`，只转交对应前缀的 `*_MODEL`、`*_API_KEY` 和可选的 `*_BASE_URL`。请先核对服务地址和计费方式。配置不全会退出。脚本不读取项目的 `.env.gateway`、管理后台配置、生产数据库或用户文件。

```bash
node eval/run.mjs --live --limit 1
node eval/run.mjs --live > /tmp/open-flow-bot-live.json
```

基础文件套件每题最多 6 个模型步骤，默认顺序运行全部 30 题。`--limit N` 只取前 N 题。每一次请求都可能产生费用。一次 turn 超过 120 秒或本地调用异常时停止后续任务，避免重复发起状态不明的请求。已经发出的请求仍可能计费。

## 范围与评分

- 每组 10 题。读取题检查最终答案和输入原文，修改题检查 patch 和文件的完整字节，转换题检查新文件、原文及 JSON 结构或逐行文本。用例在 [cases.mjs](cases.mjs)。
- 每题使用独立会话和清空的工作目录。必须先成功读取输入，完成回合并给出最终回复。工具失败后如能纠正，单独记录工具错误。未完成、等待审批、答案错误和超时都计为未通过。
- API 和执行器均为临时进程，只监听回环地址。评测明确使用 `SANDBOX_MODE=none`，仅供本机受信任的文件测试。Bot 白名单和中间服务只允许指定文件的读取、修改和写入。执行器不接收模型凭证。此套件不覆盖 shell、浏览器、审批决策或生产沙箱。
- JSON 包含每题结果、成功率、回合耗时 P50/P95、工具调用与错误数、等待审批数、token 和估算费用。费用依赖后端价格配置，零值不能证明免费。比较时请固定模型、用例、数量和运行环境，分别记录多次结果。
- 全部通过时退出码为 0，离线模式还要求工具无错误。超时或评测异常时仅报告已尝试的题目，须同时看 `attempted` 和退出码。
## D1 · 同条件对照

每一版在相同环境各运行三次。基线在改代码前保存，候选在重新构建后保存。建议同时保留 Git 版本、未提交改动的指纹、Rust 工具链与二进制构建模式。样本编号按题库顺序固定。

```bash
for i in 1 2 3; do node eval/run.mjs > "before$i.json" || break; done
# 在候选版本上重新构建 API 和执行器
for i in 1 2 3; do node eval/run.mjs > "after$i.json" || break; done
node --test eval/metrics.test.mjs
node eval/compare.mjs before?.json -- after?.json > comparison.json
node eval/replay.mjs > scenarios.json
```

- 比较器按题库内容、题目顺序、模型、供应商、地址指纹、参数、工具、单价和运行环境检查一致性。协议版本随评分规则变化更新。首次完成率按一次独立回合计算，工具纠错另计。耗时分位数使用最近秩，标明计时样本数。未尝试、工具错误、等待审批和具体行号均可追溯。配置差异、数据不完整、回归或候选有失败时退出码非零。
- 真实请求可通过环境变量 `EVAL_INPUT_USD_PER_MILLION` 和 `EVAL_OUTPUT_USD_PER_MILLION` 指定每百万 token 的美元价格。单价未知时总费用、成功任务均摊费用均为 `null`。离线模式同样保留未知。自动文件题中人工审批、纠错、补救和人工等待均为零。需要人工的场景单列。
- `replay.mjs` 需安装 admin 开发依赖和 Chromium。按 A、B、C、D 复用临时账号、模拟模型和回环收件箱，保存每个场景的确定性断言和复现命令。失败分类是定位起点。浏览器专项检查对应界面，平台错误另查权限和环境。主观评分使用独立记录，见[本次验收](../docs/upgrade-acceptance.md#d1)。
