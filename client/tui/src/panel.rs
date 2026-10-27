use crate::api;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Messages,
    Files,
    Notifications,
    Search,
    Bots,
    Models,
    Providers,
    Settings,
    Secrets,
    Devices,
    Users,
    Audit,
    Metrics,
    Snapshots,
    Backups,
    Skills,
    Memories,
    Goals,
    Jobs,
    Webhooks,
    Hooks,
    Plugins,
    Mcp,
    Subagents,
    Credentials,
    Config,
    Info,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Messages => "消息",
            Kind::Files => "文件",
            Kind::Notifications => "通知",
            Kind::Search => "搜索",
            Kind::Bots => "Bot",
            Kind::Models => "模型",
            Kind::Providers => "供应商",
            Kind::Settings => "设置",
            Kind::Secrets => "密钥",
            Kind::Devices => "设备",
            Kind::Users => "用户",
            Kind::Audit => "审计",
            Kind::Metrics => "状态",
            Kind::Snapshots => "快照",
            Kind::Backups => "备份",
            Kind::Skills => "技能",
            Kind::Memories => "记忆",
            Kind::Goals => "目标",
            Kind::Jobs => "定时任务",
            Kind::Webhooks => "Webhook",
            Kind::Hooks => "钩子",
            Kind::Plugins => "插件",
            Kind::Mcp => "MCP",
            Kind::Subagents => "子代理",
            Kind::Credentials => "浏览器凭据",
            Kind::Config => "服务端配置",
            Kind::Info => "信息",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    OpenPanel(Kind),
    Search(String),
    PromptRename(String),
    PromptHeartbeat(String),
    ConvRename { id: String, title: String },
    HeartbeatSet { id: String, secs: i64 },
    ConvArchive(String),
    ConvDelete(String),
    ConvBranch(String),
    ConvExport(String),
    ConvCompress(String),
    MsgDelete(String, i64),
    MsgRegen(String, i64),
    FileDelete(String),
    FileText(String),
    NotifRead(String),
    NotifReadAll,
    NotifDelete(String),
    HeartbeatStop(String),
    HeartbeatPause(String),
    HeartbeatResume(String),
    BotArchive(String),
    BotRestore(String),
    SettingEdit { key: String, value: String },
    SecretSet { name: String, value: String },
    DeviceRevoke(String),
    DeviceRotate(String),
    UserCreate { name: String, email: String },
    UserDelete(String),
    SnapshotRestore(String),
    SnapshotCreate,
    BackupCreate,
    BackupVerify(String),
    SecretRotate,
    SecretDelete(String),
    ConfigRestart,
    ConversationInfo(String),
    FileDownload(String),
    Submit(FormKind, Vec<String>),
    SnapshotDiff(String),
    SearchIndex,
    PairCode,
    ProfileDelete { provider: String, model: String },
    ProviderDelete(String),
    McpDelete(String),
    BotSettings(String),
    BotRename { id: String, name: String },
    SkillDelete(String),
    SkillArchive(String),
    MemoryDelete(String),
    GoalDone(String),
    GoalDelete(String),
    JobRun(String),
    JobCancel(String),
    JobDelete(String),
    WebhookRotate(String),
    WebhookDelete(String),
    HookTest(String),
    HookDelete(String),
    McpRefresh(String),
    SubagentCancel(String),
}

#[derive(Default)]
pub struct Panel {
    pub kind_rows: Vec<api::Item>,
    pub sel: usize,
    pub loading: bool,
    pub err: Option<String>,
    pub detail: Option<(String, Vec<String>)>,
}

pub enum PromptKind {
    Rename(String),
    Heartbeat(String),
    Setting { key: String },
    Secret { name: String },
    User { name: String },
    BotRename(String),
    Search,
    MemorySearch,
}

pub struct Prompt {
    pub label: String,
    pub ed: crate::app::Ed,
    pub kind: PromptKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FormKind {
    BotCreate,
    BotEdit(String),
    ProfileUpsert,
    ProviderCreate,
    ProviderEdit(String),
    JobCreate,
    WebhookCreate,
    HookCreate,
    McpCreate,
    McpCall,
    SkillUpsert,
    MemoryAdd,
    GoalCreate,
    SubagentRun,
    DevicePush(String),
    UserRole(String),
    MemoryEdit(String),
    CredentialPut,
    BotSettings(String),
    ConfigEdit { key: String },
    CredentialDelete(String),
    JobEdit(String),
    WebhookEdit(String),
    HookEdit(String),
    McpEdit(String),
}

pub struct Field {
    pub label: String,
    pub value: crate::app::Ed,
    pub hint: String,
}

pub struct Form {
    pub title: String,
    pub kind: FormKind,
    pub fields: Vec<Field>,
    pub cur: usize,
}

impl Form {
    pub fn new(title: &str, kind: FormKind, fields: &[(&str, &str, &str)]) -> Self {
        Self {
            title: title.to_string(),
            kind,
            fields: fields
                .iter()
                .map(|(label, value, hint)| Field {
                    label: label.to_string(),
                    value: {
                        let mut ed = crate::app::Ed::default();
                        ed.set(value);
                        ed
                    },
                    hint: hint.to_string(),
                })
                .collect(),
            cur: 0,
        }
    }
}

pub struct Confirm {
    pub text: String,
    pub act: Act,
}
