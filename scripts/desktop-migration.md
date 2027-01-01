# 将旧账号的个人记录迁入 open flow bot 桌面端

[迁移工具](desktop_migrate.py) 适用于已升级到当前表结构的 SQLite 离线快照。需要 Python 3.10+、带 FTS5 的 SQLite 和支持文件锁的本地文件系统。先在目标 Mac 上登录一次、打开个人工作区，再完全退出桌面端。工具会检查该账号的 `host.lock`。

## 范围

- 复制本账号的助手名称与系统指令、会话、已结束回合、已保存的用户与助手正文、历史用量、附件、记忆、技能版本、非命令型计划及从未邀请其他账号的个人群。保留原始文件和发送顺序，按本机位置重建文件路径。历史费用随回合保留，计费流水留在服务器。
- 将账号映射到本机的 `default`。源库自带的 `default` 助手使用独立 ID，保留目标库原有助手。同 ID 的其他本机记录发生冲突时整批停止。迁入记忆需要确认，技能和计划初始停用。重新启用前核对旧端最后一期和实际工作路径。
- 设备、账号密码、设置密钥、授权、浏览器登录态、审批、工具调用与返回、草稿、命令型计划、工作区目录和真人群聊留在源端。有过邀请记录的群即使其他成员已退出也单独保留。项目文件请在本机另选目录并重新授权。
- 迁移包是明文。用户写在聊天、指令、技能或附件中的敏感内容会原样保留。使用受控的存储和传输方式，单独保存导出回执中的 `migration_id`。

## 导出

在仓库根目录执行。例子使用默认 Docker 数据卷的离线副本。保持源实例、账号 ID 和桌面端登录时的值完全一致。先停旧实例写入与任务调度，取得包含最新提交的 SQLite 一致性快照和对应文件目录。不要只复制仍在运行的 WAL 数据库主文件。

```sh
SERVER='https://open-flow-bot.example'
USER_ID='alice'
SOURCE_DB="$HOME/open-flow-bot-snapshot/db/agent.db"
FILES_ROOT="$HOME/open-flow-bot-snapshot/files"
PACKAGE="$HOME/open-flow-bot-transfer/alice"
python3 scripts/desktop_migrate.py preflight --server "$SERVER" --user-id "$USER_ID" --source-db "$SOURCE_DB"
python3 scripts/desktop_migrate.py export --server "$SERVER" --user-id "$USER_ID" --source-db "$SOURCE_DB" --files-root "$FILES_ROOT" --package "$PACKAGE"
```

核对 `counts`、`historical_usage`、`blob_bytes`、`enabled_jobs` 和 `shared_groups`。`interrupted_turns` 单独统计中断回合，迁入后保留中断状态、已保存的正文和用量。恢复检查点、待执行的工具调用和审批凭证留在源端，中断历史不会自动继续。若中断前的操作可能已产生外部影响，请核对旧端记录。

`blockers` 中的待审批、排队、暂停和执行中任务仍会阻止切换。先在旧端完成或停止这些任务，再取得快照。工具以只读方式打开源库，管理员负责暂停旧任务、切换执行归属和保持旧端只读。

每个账号和版本使用独立空目录。记录按 256 行分批写入，附件只从 `FILES_ROOT/账号ID/内容摘要` 读取，忽略数据库内的主机路径。路径使用物理目录，拒绝符号链接和文件硬链接。传输中断后可以重新导出，完整附件校验后复用，记录文件整批重建。源快照变化后另选空目录。

## 导入与核对

将整个导出目录放到目标 Mac，设置相同的 `SERVER`、`USER_ID` 和新的本机 `PACKAGE`。以导出时单独保存的迁移 ID 验证清单。

```sh
APP_DATA="$HOME/Library/Application Support/app.wency.desktop"
MIGRATION_ID='替换为导出时获得的 64 位迁移 ID'
python3 scripts/desktop_migrate.py import --server "$SERVER" --user-id "$USER_ID" --package "$PACKAGE" --app-data "$APP_DATA" --migration-id "$MIGRATION_ID"
python3 scripts/desktop_migrate.py verify --server "$SERVER" --user-id "$USER_ID" --package "$PACKAGE" --app-data "$APP_DATA" --migration-id "$MIGRATION_ID"
```

`APP_DATA` 下的账号目录由服务器和账号 ID 的 JSON 数组计算 SHA-256。导入先保留目标库快照，向同一文件系统的临时副本插入记录，附件也写入独立暂存目录。逐条读回并检查记录数、关联、文件摘要和 SQLite 完整性后才发布附件并原子替换 `db/agent.db`。本机已有同摘要文件会被复用。发布阶段发生异常时，本次新增附件移到备份区的 `failed-*.files`。进程被终止时，请在重开桌面前使用相同命令重试，工具会按切换日志核对数据库和附件。相同清单已切换时返回 `already_imported`，不会重放。此版本以一份最终离线清单切换，不合并变更后的第二份清单。

第一次重新打开桌面前执行 `verify`，确认 `verified` 后核对代表性对话、附件和个人群。后续修改过的记录可能与原始快照不同。核对完成再启用所需计划和技能。

## 回退

退出桌面端，确认没有尚在执行的任务，使用同一组参数。

```sh
python3 scripts/desktop_migrate.py rollback --server "$SERVER" --user-id "$USER_ID" --package "$PACKAGE" --app-data "$APP_DATA" --migration-id "$MIGRATION_ID"
```

回退会检查本机未结束的任务。工作区空闲后，先将当前库保存到账号的 `migration-backups/迁移ID/after-随机ID.db`。工具在 `before.db` 的副本中停用原先启用的计划并清除下次触发时间，激活该副本后输出 `paused_jobs` 数量。重新启用前先检查切换后的执行记录和调度归属。

切换后新消息保留在返回的 `preserved` 快照。本次导入新增的附件单独保存在 `preserved_files`，按摘要查找。本机原有同摘要文件和之后新增的其他文件保持原位。备份含本机原有的设备和账号数据，需按本机私有数据保管。回退不会撤销文件操作、改变服务器记录或恢复旧端任务。

## 单独转换旧真人群

[群转换工具](shared_teams_migrate.py) 只用于同一实例的两份独立离线副本。源快照须具备群文件和入群边界表结构，目标副本须完成 `shared_teams` 迁移并已存在对应账号。先停止旧群写入与派发，核对在途任务，按群预检。保留原库用于查阅，转换后使用网关模式，避免旧端同时调度。

```sh
TARGET_DB="$HOME/open-flow-bot-gateway-copy/db/agent.db"
TEAM_ID='替换为原真人群 ID'
python3 scripts/shared_teams_migrate.py preview --source-db "$SOURCE_DB" --target-db "$TARGET_DB" --team-id "$TEAM_ID"
GROUP_MIGRATION_ID='替换为预检返回的迁移 ID'
python3 scripts/shared_teams_migrate.py import --source-db "$SOURCE_DB" --target-db "$TARGET_DB" --team-id "$TEAM_ID" --migration-id "$GROUP_MIGRATION_ID"
```

工具要求群主外至少一位已加入成员。当前成员和待接受邀请的账号按 ID、名称、创建时间和启用状态核对，已退出和移除的关系不会恢复。对可见历史按入群时间和旧序号取更严格的边界，保留获准消息的 ID 和顺序。仅迁移原发送者明确发布、仍可读取并通过摘要校验的群文本附件。私聊委派、入群前的个人群内容、历史引用摘录、跨消息复用的附件链接和授权不明的助手回复留在原库。核对返回的 `omitted_messages` 与 `files`。

待批及已排队的指派保留审批状态并停止执行。助手使用新的公开 ID，尚未绑定设备，自动审批与助手读取资料默认关闭。确认后由群主自行绑定。重试会返回相同群 ID，目标群后续写入和撤权保持不变。该工具不自动上线副本或反向覆盖旧群。

## 本地自测

```sh
python3 -B -W error scripts/test_desktop_migrate.py -v
python3 -B -W error scripts/test_shared_teams_migrate.py -v
```

使用仓库迁移脚本建立临时源库和本机目标库。覆盖账号与群隔离、文件摘要、历史用量、重复导入、磁盘空间不足、文件锁、切换中断、目标冲突、错误迁移 ID、篡改记录、路径限制、未结束回合和保留新消息的回退。磁盘不足与切换中断由测试注入，未在真实生产数据上执行。
