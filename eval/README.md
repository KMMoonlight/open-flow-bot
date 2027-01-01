# Agent 文件任务评测

需要 Node.js 22+ 和 Rust。从仓库根目录运行以下命令。

```bash
cargo build --locked --manifest-path backend-rs/Cargo.toml --bin api --bin executor
node eval/run.mjs > /tmp/open-flow-bot-smoke.json
```

默认模式 `scripted-smoke` 在本机模拟流式模型响应。脚本预先知道答案和调用顺序，用来验证 API、模型适配器、工具执行、消息落库和评分。CI 运行这组检查。即使全部通过，也不能据此推断模型的任务成功率。

## 离线故障与恢复测试

```bash
node eval/run.mjs --stability 100
```

每一轮都使用同一个临时数据库和本地模拟模型，保持执行器运行。脚本先让模型接口返回 HTTP 504，检查当前回合是否失败并释放会话。下一题在文件修改已落盘且模型收到工具结果后，脚本停止自己创建的 API 进程，重新启动并恢复原回合。它会核对用量、工具调用次数、文件内容和草稿清理结果，最后发起一条新请求检查服务是否仍可用。

奇数轮模拟进程崩溃，偶数轮验证正常关闭。CI 默认运行两轮。此模式只使用测试目录和回环端口，不能与 `--live` 或 `--limit` 同用。模拟的 504 用来验证故障处理流程。长时间连接空闲、真实模型延迟和生产负载需要独立测试。

## 真实模型

若当前 shell 已配置后端的模型环境变量，显式加上 `--live` 才会发送真实请求。支持 `MODEL_PROVIDER=openai`、`anthropic` 或 `gemini`，只转交对应前缀的 `*_MODEL`、`*_API_KEY` 和可选的 `*_BASE_URL`。请先核对服务地址和计费方式。配置不全会退出。脚本不读取项目的 `.env`、管理后台配置、生产数据库或用户文件。

```bash
node eval/run.mjs --live --limit 1
node eval/run.mjs --live > /tmp/open-flow-bot-live.json
```

每题最多 6 个模型步骤，默认顺序运行全部 30 题。`--limit N` 只取前 N 题。每一次请求都可能产生费用。一次 turn 超过 120 秒或本地调用异常时停止后续任务，避免重复发起状态不明的请求。已经发出的请求仍可能计费。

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
