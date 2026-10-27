use std::collections::HashSet;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::Value;

use crate::api::{self, Approval, Bot, Chat, Page, Row};
use crate::panel::{Act as PAct, Confirm, Kind, Panel, Prompt, PromptKind};
use crate::conf::{self, Conf};
use crate::text;
use crate::ws::In as WsIn;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Pair,
    Main,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    List,
    Input,
}

#[derive(Default)]
pub struct Ed {
    pub buf: Vec<char>,
    pub cur: usize,
}

impl Ed {
    pub fn text(&self) -> String {
        self.buf.iter().collect()
    }

    pub fn set(&mut self, s: &str) {
        self.buf = s.chars().collect();
        self.cur = self.buf.len();
    }

    pub fn clear(&mut self) {
        self.buf.clear();
        self.cur = 0;
    }

    pub fn empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn insert(&mut self, s: &str) {
        for c in s.chars() {
            if c == '\r' || c == '\u{1b}' {
                continue;
            }
            self.buf.insert(self.cur, c);
            self.cur += 1;
        }
    }

    pub fn back(&mut self) {
        if self.cur > 0 {
            self.cur -= 1;
            self.buf.remove(self.cur);
        }
    }

    pub fn del(&mut self) {
        if self.cur < self.buf.len() {
            self.buf.remove(self.cur);
        }
    }

    pub fn left(&mut self) {
        self.cur = self.cur.saturating_sub(1);
    }

    pub fn right(&mut self) {
        if self.cur < self.buf.len() {
            self.cur += 1;
        }
    }
}

pub struct Act {
    pub tool: String,
    pub arg: String,
    pub done: bool,
    pub ok: bool,
}

#[derive(Default)]
pub struct View {
    pub id: Option<String>,
    pub rows: Vec<Row>,
    pub first_seq: i64,
    pub last_seq: i64,
    pub more_older: bool,
    pub loading: bool,
    pub gen: u64,
    pub turn: Option<String>,
    pub turn_start: Option<Instant>,
    pub acts: Vec<Act>,
}


fn bot_field(title: &str) -> String {
    title
        .trim()
        .trim_start_matches('●')
        .trim_start_matches('○')
        .trim()
        .to_string()
}

pub struct FileUp {
    pub token: String,
    pub id: String,
    pub name: String,
    pub err: Option<String>,
}

impl FileUp {
    pub fn ready(&self) -> bool {
        !self.id.is_empty() && self.err.is_none()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Node {
    Bot(usize),
    Chat(usize),
}

pub struct PairForm {
    pub server: Ed,
    pub code: Ed,
    pub focus: usize,
    pub err: Option<String>,
    pub busy: bool,
}

pub enum Msg {
    Start,
    Tick,
    Key(KeyEvent),
    Paste(String),
    Paired(Result<api::Pair, api::E>),
    Booted(Result<api::Boot, api::E>),
    Chats(Vec<Chat>),
    Bots(Vec<Bot>),
    BotCreated(Result<Bot, api::E>),
    Uploaded(String, Result<api::Upload, api::E>),
    Loaded(Kind, Result<Vec<api::Item>, api::E>),
    Acted(Result<String, api::E>),
    UnreadCount(i64),
    TurnInfo(Result<api::TurnInfo, api::E>),
    Detail(String, Vec<String>),
    Created(Result<Chat, api::E>),
    Opened(u64, Result<Page, api::E>),
    Older(u64, Result<Page, api::E>),
    Tail(u64, Result<Page, api::E>),
    Sent(Result<(), api::E>),
    Cancelled(Result<(), api::E>),
    ApList(Vec<Approval>),
    Decided(Result<(), api::E>),
    Poll(Result<Value, api::E>),
    Ws(WsIn),
}

pub enum Cmd {
    Pair { server: String, code: String },
    Logout,
    Boot,
    Chats,
    CreateBot { name: String },
    Upload { token: String, path: String },
    Load {
        kind: Kind,
        conv: Option<String>,
        query: Option<String>,
    },
    Act(PAct),
    Unread,
    TurnInfo { id: String },
    Detail { path: String, title: String },
    NewChat { bot: String },
    Open { conv: String },
    Older { conv: String, before: i64 },
    Tail { conv: String, after: i64 },
    Send {
        conv: String,
        text: String,
        cid: String,
        attachments: Vec<String>,
    },
    Cancel { turn: String },
    ApList,
    Decide { id: String, decision: String, answer: Option<String> },
    Poll,
}

pub struct App {
    pub stage: Stage,
    pub focus: Focus,
    pub server: String,
    pub flag_server: String,
    pub token: String,
    pub user: String,
    pub pair: PairForm,
    pub bots: Vec<Bot>,
    pub bot: String,
    pub bot_form: Option<Ed>,
    pub bot_err: Option<String>,
    pub files: Vec<FileUp>,
    send_after_upload: bool,
    pub panel: Option<(Kind, Panel)>,
    pub palette: Option<(Ed, Vec<(String, PAct)>)>,
    pub prompt: Option<Prompt>,
    pub confirm: Option<Confirm>,
    pub form: Option<crate::panel::Form>,
    pub unread: i64,
    pub chats: Vec<Chat>,
    pub sel: usize,
    pub view: View,
    pub input: Ed,
    pub hist: Vec<String>,
    pub hpos: Option<usize>,
    pub approvals: Vec<Approval>,
    pub ap_done: HashSet<String>,
    pub ap_wait: bool,
    pub ap_open: bool,
    pub ap_ans: Ed,
    pub ap_idx: usize,
    pub ap_prev: Vec<String>,
    pub toast: Option<(String, Instant)>,
    pub live: bool,
    pub booted: bool,
    pub sending: bool,
    pub last_sent: Option<String>,
    pub pending: Option<String>,
    pub last_seq: i64,
    pub scroll: u16,
    pub prev_lines: usize,
    pub page_step: u16,
    pub ap_box: Option<ratatui::layout::Rect>,
    pub quit: bool,
    last_boot: Instant,
    last_poll: Instant,
    last_toast: Instant,
    last_unread: Instant,
}

impl App {
    pub fn new(server: String, token: String) -> Self {
        let given = server.clone();
        let baked = conf::load();
        let server = if server.is_empty() { baked.server.clone() } else { server };
        let token = if token.is_empty() { baked.token } else { token };
        let mut pair = PairForm {
            server: Ed::default(),
            code: Ed::default(),
            focus: if given.is_empty() { 0 } else { 1 },
            err: None,
            busy: false,
        };
        pair.server.set(&given);
        Self {
            stage: Stage::Pair,
            focus: Focus::Input,
            server,
            flag_server: given,
            token,
            user: if baked.name.is_empty() { String::new() } else { baked.name },
            pair,
            bots: Vec::new(),
            bot: String::new(),
            bot_form: None,
            bot_err: None,
            files: Vec::new(),
            send_after_upload: false,
            panel: None,
            palette: None,
            prompt: None,
            confirm: None,
            form: None,
            unread: 0,
            chats: Vec::new(),
            sel: 0,
            view: View::default(),
            input: Ed::default(),
            hist: Vec::new(),
            hpos: None,
            approvals: Vec::new(),
            ap_done: HashSet::new(),
            ap_wait: false,
            ap_open: false,
            ap_ans: Ed::default(),
            ap_idx: 0,
            ap_prev: Vec::new(),
            toast: None,
            live: false,
            booted: false,
            sending: false,
            last_sent: None,
            pending: None,
            last_seq: 0,
            scroll: 0,
            prev_lines: 0,
            page_step: 10,
            ap_box: None,
            quit: false,
            last_boot: Instant::now(),
            last_poll: Instant::now(),
            last_toast: Instant::now(),
            last_unread: Instant::now(),
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
        self.last_toast = Instant::now();
    }

    pub fn tree(&self) -> Vec<Node> {
        let mut out = Vec::new();
        for (bi, bot) in self.bots.iter().enumerate() {
            out.push(Node::Bot(bi));
            for (ci, chat) in self.chats.iter().enumerate() {
                if chat.bot_id == bot.id {
                    out.push(Node::Chat(ci));
                }
            }
        }
        for (ci, chat) in self.chats.iter().enumerate() {
            if !self.bots.iter().any(|b| b.id == chat.bot_id) {
                out.push(Node::Chat(ci));
            }
        }
        out
    }

    pub fn rows(&self) -> usize {
        self.tree().len()
    }

    pub fn bot_name(&self) -> String {
        self.bots
            .iter()
            .find(|b| b.id == self.bot)
            .map(|b| b.name.clone())
            .unwrap_or_default()
    }

    pub fn target_bot(&self) -> String {
        match self.tree().get(self.sel) {
            Some(Node::Bot(i)) => self.bots[*i].id.clone(),
            Some(Node::Chat(ci)) => self.chats[*ci].bot_id.clone(),
            None => self.bot.clone(),
        }
    }

    fn pick_bot(&mut self) {
        let has = |bots: &Vec<Bot>, id: &str| bots.iter().any(|b| b.id == id);
        if !self.bot.is_empty() && has(&self.bots, &self.bot) {
            return;
        }
        self.bot = if has(&self.bots, "default") {
            "default".to_string()
        } else {
            self.bots.first().map(|b| b.id.clone()).unwrap_or_default()
        };
    }

    fn sync_sel(&mut self) {
        if let Some(id) = &self.view.id {
            let pos = self.tree().iter().position(|n| match n {
                Node::Chat(ci) => &self.chats[*ci].id == id,
                Node::Bot(_) => false,
            });
            if let Some(pos) = pos {
                self.sel = pos;
                return;
            }
        }
        let rows = self.rows();
        if self.sel >= rows {
            self.sel = rows.saturating_sub(1);
        }
    }

    pub fn update(&mut self, msg: Msg) -> Vec<Cmd> {
        match msg {
            Msg::Start => {
                if self.token.is_empty() {
                    self.stage = Stage::Pair;
                    Vec::new()
                } else {
                    self.stage = Stage::Main;
                    self.last_boot = Instant::now();
                    vec![Cmd::Boot]
                }
            }
            Msg::Tick => self.on_tick(),
            Msg::Key(k) => self.on_key(k),
            Msg::Paste(s) => {
                if self.stage == Stage::Pair {
                    self.pair_field().insert(&text::clean(&s));
                } else if self.ap_open {
                    self.ap_ans.insert(&text::clean(&s).replace('\n', " "));
                } else if let Some(cmds) = self.attach_paths(&s) {
                    return cmds;
                } else {
                    self.input.insert(&text::clean(&s));
                }
                Vec::new()
            }
            Msg::Paired(res) => match res {
                Ok(pair) => {
                    self.token = pair.token;
                    self.pair.busy = false;
                    self.pair.err = None;
                    self.stage = Stage::Main;
                    self.booted = false;
                    self.last_boot = Instant::now();
                    let _ = conf::save(&Conf {
                        server: self.server.clone(),
                        token: self.token.clone(),
                        name: self.user.clone(),
                    });
                    vec![Cmd::Boot]
                }
                Err(e) => {
                    let wrong = wrong_server(&e);
                    self.pair.busy = false;
                    self.pair.err = Some(if wrong {
                        "服务端地址不正确".to_string()
                    } else {
                        e.msg
                    });
                    self.pair.focus = usize::from(!wrong);
                    Vec::new()
                }
            },
            Msg::Booted(res) => match res {
                Ok(boot) => self.on_boot(boot),
                Err(e) => {
                    let wrong = wrong_server(&e);
                    if e.status == Some(401) || wrong {
                        self.token.clear();
                        self.pair.err = Some(if wrong {
                            "服务端地址不正确".to_string()
                        } else {
                            e.msg
                        });
                        self.pair.busy = false;
                        self.pair.code = Ed::default();
                        self.pair.server = Ed::default();
                        if self.flag_server.is_empty() {
                            self.server.clear();
                        } else {
                            self.server = self.flag_server.clone();
                            self.pair.server.set(&self.flag_server);
                        }
                        self.pair.focus = 0;
                        self.stage = Stage::Pair;
                        let _ = conf::save(&Conf {
                            server: self.server.clone(),
                            token: String::new(),
                            name: self.user.clone(),
                        });
                        vec![Cmd::Logout]
                    } else {
                        self.live = false;
                        self.toast(e.msg);
                        Vec::new()
                    }
                }
            },
            Msg::Chats(list) => {
                self.chats = list;
                let rows = self.rows();
                if self.sel >= rows {
                    self.sel = rows.saturating_sub(1);
                }
                Vec::new()
            }
            Msg::Bots(list) => {
                self.bots = list;
                self.bots.sort_by_key(|b| b.name.to_lowercase());
                self.pick_bot();
                let rows = self.rows();
                if self.sel >= rows {
                    self.sel = rows.saturating_sub(1);
                }
                Vec::new()
            }
            Msg::Uploaded(token, res) => {
                if let Some(file) = self.files.iter_mut().find(|f| f.token == token) {
                    match res {
                        Ok(up) => {
                            file.id = up.id;
                            if !up.name.is_empty() {
                                file.name = up.name;
                            }
                        }
                        Err(e) => file.err = Some(e.msg),
                    }
                }
                if self.send_after_upload && self.files.iter().all(|f| f.ready() || f.err.is_some()) {
                    self.send_after_upload = false;
                    if self.files.iter().any(|f| f.err.is_some()) {
                        let err = self
                            .files
                            .iter()
                            .find_map(|f| f.err.clone())
                            .unwrap_or_default();
                        self.toast(err);
                        return Vec::new();
                    }
                    return self.send();
                }
                Vec::new()
            }
            Msg::Loaded(kind, res) => {
                let conv = self.view.id.clone();
                let panel = match &mut self.panel {
                    Some((open, panel)) if *open == kind => panel,
                    _ => return Vec::new(),
                };
                panel.loading = false;
                match res {
                    Ok(rows) => {
                        panel.kind_rows = rows;
                        panel.err = None;
                        if panel.sel >= panel.kind_rows.len() {
                            panel.sel = panel.kind_rows.len().saturating_sub(1);
                        }
                    }
                    Err(e) => panel.err = Some(e.msg),
                }
                let _ = conv;
                Vec::new()
            }
            Msg::Acted(res) => {
                let open = self.panel.as_ref().map(|(kind, _)| *kind);
                match res {
                    Ok(msg) => {
                        self.toast(msg);
                        match open {
                            Some(kind) => vec![Cmd::Load {
                                kind,
                                conv: self.view.id.clone(),
                                query: None,
                            }],
                            None => Vec::new(),
                        }
                    }
                    Err(e) => {
                        self.toast(e.msg);
                        Vec::new()
                    }
                }
            }
            Msg::Detail(title, lines) => {
                if self.panel.is_none() {
                    self.panel = Some((Kind::Info, Panel::default()));
                }
                if let Some((_, panel)) = self.panel.as_mut() {
                    panel.detail = Some((title, lines));
                }
                Vec::new()
            }
            Msg::UnreadCount(count) => {
                self.unread = count;
                Vec::new()
            }
            Msg::TurnInfo(res) => match res {
                Ok(info) => {
                    let tokens = info.total_tokens;
                    self.toast(format!(
                        "{} · {} tokens · ${:.3}",
                        info.status,
                        tokens,
                        info.cost_usd
                    ));
                    Vec::new()
                }
                Err(e) => {
                    self.toast(e.msg);
                    Vec::new()
                }
            },
            Msg::BotCreated(res) => match res {
                Ok(bot) => {
                    self.bot_form = None;
                    self.bot_err = None;
                    self.bot = bot.id.clone();
                    if !self.bots.iter().any(|b| b.id == bot.id) {
                        self.bots.push(bot);
                    }
                    self.bots.sort_by_key(|b| b.name.to_lowercase());
                    self.sync_sel();
                    self.focus = Focus::Input;
                    vec![Cmd::NewChat {
                        bot: self.bot.clone(),
                    }]
                }
                Err(e) => {
                    self.bot_err = Some(e.msg);
                    Vec::new()
                }
            },
            Msg::Created(res) => match res {
                Ok(chat) => {
                    let bot_id = if chat.bot_id.is_empty() {
                        self.bot.clone()
                    } else {
                        chat.bot_id.clone()
                    };
                    self.bot = bot_id.clone();
                    self.chats.insert(
                        0,
                        Chat {
                            id: chat.id.clone(),
                            title: if chat.title.is_empty() {
                                "新对话".to_string()
                            } else {
                                chat.title
                            },
                            bot_id,
                        },
                    );
                    self.sel = 0;
                    self.focus = Focus::Input;
                    let mut cmds = self.open(chat.id);
                    self.sync_sel();
                    if let Some(text) = self.pending.take() {
                        if let Some(conv) = self.view.id.clone() {
                            self.last_sent = Some(text.clone());
                            self.sending = true;
                            cmds.push(Cmd::Send {
                                conv,
                                text,
                                cid: uuid::Uuid::new_v4().to_string(),
                                attachments: Vec::new(),
                            });
                        }
                    }
                    cmds
                }
                Err(e) => {
                    self.toast(e.msg);
                    Vec::new()
                }
            },
            Msg::Opened(gen, res) => {
                if gen != self.view.gen {
                    return Vec::new();
                }
                self.view.loading = false;
                match res {
                    Ok(page) => {
                        self.view.rows = page.rows;
                        self.view.first_seq = page.first_seq;
                        self.view.last_seq = page.last_seq;
                        self.view.more_older = page.has_more;
                        self.scroll = 0;
                        self.prev_lines = 0;
                    }
                    Err(e) => self.toast(e.msg),
                }
                Vec::new()
            }
            Msg::Older(gen, res) => {
                self.view.loading = false;
                if gen != self.view.gen {
                    return Vec::new();
                }
                match res {
                    Ok(page) if !page.rows.is_empty() => {
                        let mut rows = page.rows;
                        rows.extend(std::mem::take(&mut self.view.rows));
                        self.view.rows = rows;
                        self.view.first_seq = page.first_seq;
                        self.view.more_older = page.has_more;
                        self.scroll = self.scroll.saturating_add(1);
                    }
                    Ok(_) => self.view.more_older = false,
                    Err(e) => {
                        self.view.more_older = false;
                        self.toast(e.msg);
                    }
                }
                Vec::new()
            }
            Msg::Tail(gen, res) => {
                if gen != self.view.gen {
                    return Vec::new();
                }
                if let Ok(page) = res {
                    for row in page.rows {
                        self.absorb(row);
                    }
                    if page.first_seq > 0
                        && (self.view.first_seq == 0 || page.first_seq < self.view.first_seq)
                    {
                        self.view.first_seq = page.first_seq;
                        self.view.more_older = page.has_more;
                    }
                }
                Vec::new()
            }
            Msg::Sent(res) => {
                self.sending = false;
                match res {
                    Ok(()) => {
                        self.last_sent = None;
                        let mut cmds = vec![Cmd::Chats];
                        if let Some(conv) = self.view.id.clone() {
                            cmds.push(Cmd::Tail {
                                conv,
                                after: self.view.last_seq,
                            });
                        }
                        cmds
                    }
                    Err(e) => {
                        if self.input.empty() {
                            if let Some(text) = self.last_sent.take() {
                                self.input.set(&text);
                            }
                        }
                        self.toast(e.msg);
                        Vec::new()
                    }
                }
            }
            Msg::Cancelled(res) => {
                match res {
                    Ok(()) => self.toast("已停止"),
                    Err(e) => self.toast(e.msg),
                }
                for row in self.view.rows.iter_mut() {
                    row.streaming = false;
                }
                self.sending = false;
                self.view.turn = None;
                if self.view.rows.last().is_some_and(|r| r.text.trim().is_empty()) {
                    self.view.rows.pop();
                }
                if let Some(conv) = self.view.id.clone() {
                    vec![Cmd::Tail {
                        conv,
                        after: self.view.last_seq,
                    }]
                } else {
                    Vec::new()
                }
            }
            Msg::ApList(list) => {
                let had = !self.approvals.is_empty();
                let asked = self.ap_wait;
                self.ap_wait = false;
                self.approvals = self.keep_aps(list);
                if !self.approvals.is_empty() && !had {
                    self.ap_open = true;
                    self.reset_ap_form();
                }
                if self.approvals.is_empty() {
                    self.ap_open = false;
                    self.ap_ans.clear();
                    if asked {
                        self.toast("没有待审批");
                    }
                }
                Vec::new()
            }
            Msg::Decided(res) => {
                if let Err(e) = res {
                    if e.status != Some(409) {
                        self.ap_done.clear();
                    }
                    self.toast(e.msg);
                }
                vec![Cmd::ApList]
            }
            Msg::Poll(res) => match res {
                Ok(v) => self.on_poll(v),
                Err(e) => {
                    self.live = false;
                    if e.status == Some(401) {
                        self.token.clear();
                        self.pair.err = Some(e.msg);
                        self.pair.server.set(&self.server);
                        self.pair.focus = 1;
                        self.stage = Stage::Pair;
                        let _ = conf::save(&Conf {
                            server: self.server.clone(),
                            token: String::new(),
                            name: self.user.clone(),
                        });
                        return vec![Cmd::Logout];
                    }
                    Vec::new()
                }
            },
            Msg::Ws(frame) => self.on_ws(frame),
        }
    }

    fn on_boot(&mut self, boot: api::Boot) -> Vec<Cmd> {
        self.booted = true;
        self.live = true;
        if !boot.name.is_empty() {
            self.user = boot.name;
        }
        self.last_seq = self.last_seq.max(boot.last_seq);
        let had_approvals = !self.approvals.is_empty();
        self.approvals = self.keep_aps(boot.approvals);
        if !self.approvals.is_empty() && !had_approvals {
            self.ap_open = true;
            self.reset_ap_form();
        }
        self.chats = boot.chats;
        self.bots = boot.bots;
        self.pick_bot();
        self.sync_sel();
        let _ = conf::save(&Conf {
            server: self.server.clone(),
            token: self.token.clone(),
            name: self.user.clone(),
        });
        let mut cmds = vec![Cmd::ApList, Cmd::Unread];
        if self.view.id.is_none() {
            if let Some(chat) = self.chats.first() {
                let conv = chat.id.clone();
                cmds.extend(self.open(conv));
            }
        } else if let Some(conv) = self.view.id.clone() {
            cmds.push(Cmd::Tail {
                conv,
                after: self.view.last_seq,
            });
        }
        cmds
    }

    fn keep_aps(&self, list: Vec<Approval>) -> Vec<Approval> {
        list.into_iter()
            .filter(|a| !self.ap_done.contains(&a.id))
            .collect()
    }

    fn on_tick(&mut self) -> Vec<Cmd> {
        let mut cmds = self.on_tick_inner();
        if self.booted && self.stage == Stage::Main && self.last_unread.elapsed() > Duration::from_secs(20)
        {
            self.last_unread = Instant::now();
            cmds.push(Cmd::Unread);
        }
        cmds
    }

    fn on_tick_inner(&mut self) -> Vec<Cmd> {
        if let Some((_, at)) = self.toast {
            if at.elapsed() > Duration::from_secs(4) {
                self.toast = None;
            }
        }
        if self.stage != Stage::Main {
            return Vec::new();
        }
        if !self.booted && !self.sending && self.last_boot.elapsed() > Duration::from_secs(3) {
            self.last_boot = Instant::now();
            return vec![Cmd::Boot];
        }
        if self.booted && !self.live && self.last_poll.elapsed() > Duration::from_secs(4) {
            self.last_poll = Instant::now();
            return vec![Cmd::Poll];
        }
        Vec::new()
    }

    fn pair_field(&mut self) -> &mut Ed {
        if self.pair.focus == 0 {
            &mut self.pair.server
        } else {
            &mut self.pair.code
        }
    }

    fn on_key(&mut self, k: KeyEvent) -> Vec<Cmd> {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        if ctrl && matches!(k.code, KeyCode::Char('c') | KeyCode::Char('q')) {
            self.quit = true;
            return Vec::new();
        }
        match self.stage {
            Stage::Pair => match k.code {
                KeyCode::Tab | KeyCode::BackTab => {
                    self.pair.focus = 1 - self.pair.focus;
                    self.pair.err = None;
                    Vec::new()
                }
                KeyCode::Enter => self.submit_pair(),
                KeyCode::Esc => {
                    self.pair.focus = 0;
                    Vec::new()
                }
                KeyCode::Backspace => {
                    self.pair_field().back();
                    self.pair.err = None;
                    Vec::new()
                }
                KeyCode::Left => {
                    self.pair_field().left();
                    Vec::new()
                }
                KeyCode::Right => {
                    self.pair_field().right();
                    Vec::new()
                }
                KeyCode::Char(c) if !ctrl => {
                    self.pair_field().insert(&c.to_string());
                    self.pair.err = None;
                    Vec::new()
                }
                _ => Vec::new(),
            },
            Stage::Main => self.on_main_key(k, ctrl, alt),
        }
    }

    fn on_main_key(&mut self, k: KeyEvent, ctrl: bool, alt: bool) -> Vec<Cmd> {
        if self.form.is_some() {
            return self.on_form_key(k);
        }
        if self.prompt.is_some() {
            return self.on_prompt_key(k);
        }
        if self.confirm.is_some() {
            return self.on_confirm_key(k);
        }
        if self.palette.is_some() {
            return self.on_palette_key(k);
        }
        if self.panel.is_some() {
            return self.on_panel_key(k, ctrl);
        }
        if self.bot_form.is_some() {
            return self.on_bot_form_key(k);
        }
        if self.ap_open && !self.approvals.is_empty() {
            return self.on_approval_key(k, ctrl);
        }
        if ctrl {
            match k.code {
                KeyCode::Char('k') | KeyCode::Char('b') => {
                    if self.focus == Focus::List {
                        self.focus = Focus::Input;
                    } else {
                        self.sync_sel();
                        self.focus = Focus::List;
                    }
                    return Vec::new();
                }
                KeyCode::Char('n') => {
                    self.pending = None;
                    let bot = if self.focus == Focus::List {
                        self.target_bot()
                    } else {
                        self.bot.clone()
                    };
                    return vec![Cmd::NewChat { bot }];
                }
                KeyCode::Char('r') => return vec![Cmd::Boot],
                KeyCode::Char('i') => {
                    if let Some(turn) = self.view.turn.clone() {
                        return vec![Cmd::TurnInfo { id: turn }];
                    }
                    self.toast("当前没有运行中的 turn");
                    return Vec::new();
                }
                KeyCode::Char('p') => {
                    let items = self.palette_items();
                    self.palette = Some((Ed::default(), items));
                    return Vec::new();
                }
                KeyCode::Char('l') => return self.open_panel(Kind::Messages),
                KeyCode::Char('f') => return self.open_panel(Kind::Files),
                KeyCode::Char('o') => return self.open_panel(Kind::Notifications),
                KeyCode::Char('a') => {
                    if !self.approvals.is_empty() {
                        self.ap_open = true;
                        self.reset_ap_form();
                    }
                    self.ap_wait = true;
                    return vec![Cmd::ApList];
                }
                KeyCode::Char('e') => {
                    self.pair.server.set(&self.server);
                    self.pair.focus = 0;
                    self.pair.err = None;
                    self.stage = Stage::Pair;
                    return Vec::new();
                }
                KeyCode::Char('u') => {
                    self.scroll = self.scroll.saturating_add(self.page_step / 2);
                    return self.maybe_load_older();
                }
                KeyCode::Char('d') => {
                    self.scroll = self.scroll.saturating_sub(self.page_step / 2);
                    return Vec::new();
                }
                _ => {}
            }
        }
        match k.code {
            KeyCode::Esc => {
                if self.focus == Focus::List {
                    self.focus = Focus::Input;
                    return Vec::new();
                }
                if self.view.turn.is_some() {
                    return self.cancel_turn();
                }
                if !self.input.empty() {
                    self.input.clear();
                } else if !self.files.is_empty() {
                    self.files.clear();
                } else {
                    self.scroll = 0;
                    self.sync_sel();
                    self.focus = Focus::List;
                }
                Vec::new()
            }
            KeyCode::Tab | KeyCode::BackTab => {
                if self.focus == Focus::Input {
                    self.sync_sel();
                }
                self.focus = if self.focus == Focus::Input {
                    Focus::List
                } else {
                    Focus::Input
                };
                Vec::new()
            }
            KeyCode::PageUp => {
                self.scroll = self.scroll.saturating_add(self.page_step);
                self.maybe_load_older()
            }
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_sub(self.page_step);
                Vec::new()
            }
            _ if self.focus == Focus::List => match k.code {
                KeyCode::Up => {
                    self.sel = self.sel.saturating_sub(1);
                    Vec::new()
                }
                KeyCode::Down => {
                    if self.sel + 1 < self.rows() {
                        self.sel += 1;
                    }
                    Vec::new()
                }
                KeyCode::Enter => {
                    match self.tree().get(self.sel).copied() {
                        Some(Node::Bot(bi)) => {
                            let bot = self.bots[bi].id.clone();
                            let next = self
                                .chats
                                .iter()
                                .find(|c| c.bot_id == bot)
                                .map(|c| c.id.clone());
                            self.bot = bot.clone();
                            self.focus = Focus::Input;
                            match next {
                                Some(conv) => self.open(conv),
                                None => vec![Cmd::NewChat { bot }],
                            }
                        }
                        Some(Node::Chat(ci)) => {
                            let conv = self.chats[ci].id.clone();
                            self.focus = Focus::Input;
                            self.open(conv)
                        }
                        None => Vec::new(),
                    }
                }
                KeyCode::Char('a') if !ctrl => {
                    self.bot_err = None;
                    self.bot_form = Some(Ed::default());
                    Vec::new()
                }
                KeyCode::Char(c) if !ctrl => {
                    self.focus = Focus::Input;
                    self.input.insert(&c.to_string());
                    Vec::new()
                }
                _ => Vec::new(),
            },
            _ => self.on_input_key(k, ctrl, alt),
        }
    }

    fn open_panel(&mut self, kind: Kind) -> Vec<Cmd> {
        self.panel = Some((
            kind,
            Panel {
                loading: true,
                ..Panel::default()
            },
        ));
        vec![Cmd::Load {
            kind,
            conv: self.view.id.clone(),
            query: None,
        }]
    }

    fn palette_items(&self) -> Vec<(String, PAct)> {
        let mut items = vec![
            ("消息列表".to_string(), PAct::OpenPanel(Kind::Messages)),
            ("文件".to_string(), PAct::OpenPanel(Kind::Files)),
            ("通知".to_string(), PAct::OpenPanel(Kind::Notifications)),
            ("搜索".to_string(), PAct::Search(String::new())),
            ("重建索引".to_string(), PAct::SearchIndex),
            ("生成配对码".to_string(), PAct::PairCode),
            ("Bot".to_string(), PAct::OpenPanel(Kind::Bots)),
            ("模型".to_string(), PAct::OpenPanel(Kind::Models)),
            ("供应商".to_string(), PAct::OpenPanel(Kind::Providers)),
            ("设置".to_string(), PAct::OpenPanel(Kind::Settings)),
            ("密钥".to_string(), PAct::OpenPanel(Kind::Secrets)),
            ("设备".to_string(), PAct::OpenPanel(Kind::Devices)),
            ("用户".to_string(), PAct::OpenPanel(Kind::Users)),
            ("审计".to_string(), PAct::OpenPanel(Kind::Audit)),
            ("状态".to_string(), PAct::OpenPanel(Kind::Metrics)),
            ("快照".to_string(), PAct::OpenPanel(Kind::Snapshots)),
            ("备份".to_string(), PAct::OpenPanel(Kind::Backups)),
            ("技能".to_string(), PAct::OpenPanel(Kind::Skills)),
            ("记忆".to_string(), PAct::OpenPanel(Kind::Memories)),
            ("目标".to_string(), PAct::OpenPanel(Kind::Goals)),
            ("定时任务".to_string(), PAct::OpenPanel(Kind::Jobs)),
            ("Webhook".to_string(), PAct::OpenPanel(Kind::Webhooks)),
            ("钩子".to_string(), PAct::OpenPanel(Kind::Hooks)),
            ("插件".to_string(), PAct::OpenPanel(Kind::Plugins)),
            ("MCP".to_string(), PAct::OpenPanel(Kind::Mcp)),
            ("子代理".to_string(), PAct::OpenPanel(Kind::Subagents)),
            ("浏览器凭据".to_string(), PAct::OpenPanel(Kind::Credentials)),
            ("服务端配置".to_string(), PAct::OpenPanel(Kind::Config)),
        ];
        if let Some(conv) = self.view.id.clone() {
            items.push(("重命名".into(), PAct::PromptRename(conv.clone())));
            items.push(("导出 Markdown".into(), PAct::ConvExport(conv.clone())));
            items.push(("创建分支".into(), PAct::ConvBranch(conv.clone())));
            items.push(("压缩上下文".into(), PAct::ConvCompress(conv.clone())));
            items.push(("设置心跳".into(), PAct::PromptHeartbeat(conv.clone())));
            items.push(("暂停心跳".into(), PAct::HeartbeatPause(conv.clone())));
            items.push(("恢复心跳".into(), PAct::HeartbeatResume(conv.clone())));
            items.push(("关闭心跳".into(), PAct::HeartbeatStop(conv.clone())));
            items.push(("归档".into(), PAct::ConvArchive(conv.clone())));
            items.push(("详情".into(), PAct::ConversationInfo(conv.clone())));
            items.push(("删除".into(), PAct::ConvDelete(conv)));
        }
        items
    }

    fn on_palette_key(&mut self, k: KeyEvent) -> Vec<Cmd> {
        match k.code {
            KeyCode::Esc => {
                self.palette = None;
                Vec::new()
            }
            KeyCode::Backspace => {
                if let Some((ed, _)) = self.palette.as_mut() {
                    ed.back();
                }
                Vec::new()
            }
            KeyCode::Char(c) => {
                if let Some((ed, _)) = self.palette.as_mut() {
                    ed.insert(&c.to_string());
                }
                Vec::new()
            }
            KeyCode::Enter => {
                let Some((ed, items)) = self.palette.take() else {
                    return Vec::new();
                };
                let needle = ed.text().trim().to_lowercase();
                let picked = items
                    .iter()
                    .find(|(label, _)| needle.is_empty() || label.to_lowercase().contains(&needle))
                    .map(|(_, act)| act.clone());
                match picked {
                    Some(act) => self.dispatch(act),
                    None => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    fn dispatch(&mut self, act: PAct) -> Vec<Cmd> {
        match act {
            PAct::OpenPanel(kind) => {
                self.palette = None;
                self.open_panel(kind)
            }
            PAct::PromptRename(id) => {
                self.prompt = Some(Prompt {
                    label: "新标题".into(),
                    ed: Ed::default(),
                    kind: PromptKind::Rename(id),
                });
                Vec::new()
            }
            PAct::Search(_) => {
                self.prompt = Some(Prompt {
                    label: "搜索关键词".into(),
                    ed: Ed::default(),
                    kind: PromptKind::Search,
                });
                Vec::new()
            }
            PAct::PromptHeartbeat(id) => {
                self.prompt = Some(Prompt {
                    label: "心跳间隔（分钟）".into(),
                    ed: Ed::default(),
                    kind: PromptKind::Heartbeat(id),
                });
                Vec::new()
            }
            PAct::ConvArchive(_) => {
                self.confirm = Some(Confirm {
                    text: "归档这个对话？".into(),
                    act,
                });
                Vec::new()
            }
            PAct::ConvDelete(_) => {
                self.confirm = Some(Confirm {
                    text: "删除这个对话？不可恢复。".into(),
                    act,
                });
                Vec::new()
            }
            other => vec![Cmd::Act(other)],
        }
    }

    fn on_form_key(&mut self, k: KeyEvent) -> Vec<Cmd> {
        let Some(form) = self.form.as_mut() else {
            return Vec::new();
        };
        if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('u') {
            if let Some(field) = form.fields.get_mut(form.cur) {
                field.value.clear();
            }
            return Vec::new();
        }
        match k.code {
            KeyCode::Esc => {
                self.form = None;
                Vec::new()
            }
            KeyCode::Tab | KeyCode::Down => {
                form.cur = (form.cur + 1) % form.fields.len().max(1);
                Vec::new()
            }
            KeyCode::BackTab | KeyCode::Up => {
                let len = form.fields.len().max(1);
                form.cur = (form.cur + len - 1) % len;
                Vec::new()
            }
            KeyCode::Backspace => {
                if let Some(field) = form.fields.get_mut(form.cur) {
                    field.value.back();
                }
                Vec::new()
            }
            KeyCode::Left => {
                if let Some(field) = form.fields.get_mut(form.cur) {
                    field.value.left();
                }
                Vec::new()
            }
            KeyCode::Right => {
                if let Some(field) = form.fields.get_mut(form.cur) {
                    field.value.right();
                }
                Vec::new()
            }
            KeyCode::Char(c) => {
                if let Some(field) = form.fields.get_mut(form.cur) {
                    field.value.insert(&c.to_string());
                }
                Vec::new()
            }
            KeyCode::Enter => {
                let Some(form) = self.form.take() else {
                    return Vec::new();
                };
                let values: Vec<String> = form
                    .fields
                    .iter()
                    .map(|field| field.value.text().trim().to_string())
                    .collect();
                vec![Cmd::Act(PAct::Submit(form.kind, values))]
            }
            _ => Vec::new(),
        }
    }

    fn open_form(&mut self, form: crate::panel::Form) -> Vec<Cmd> {
        self.form = Some(form);
        Vec::new()
    }

    fn on_prompt_key(&mut self, k: KeyEvent) -> Vec<Cmd> {
        match k.code {
            KeyCode::Esc => {
                self.prompt = None;
                Vec::new()
            }
            KeyCode::Backspace => {
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.ed.back();
                }
                Vec::new()
            }
            KeyCode::Char(c) => {
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.ed.insert(&c.to_string());
                }
                Vec::new()
            }
            KeyCode::Enter => {
                let Some(prompt) = self.prompt.take() else {
                    return Vec::new();
                };
                let text = prompt.ed.text().trim().to_string();
                match prompt.kind {
                    PromptKind::Rename(id) => {
                        if text.is_empty() {
                            self.toast("标题不能为空");
                            return Vec::new();
                        }
                        vec![Cmd::Act(PAct::ConvRename { id, title: text })]
                    }
                    PromptKind::Heartbeat(id) => {
                        let Ok(mins) = text.parse::<i64>() else {
                            self.toast("请输入分钟数");
                            return Vec::new();
                        };
                        if mins < 1 {
                            self.toast("至少 1 分钟");
                            return Vec::new();
                        }
                        vec![Cmd::Act(PAct::HeartbeatSet {
                            id,
                            secs: mins * 60,
                        })]
                    }
                    PromptKind::Setting { key } => {
                        if text.is_empty() {
                            self.toast("值不能为空");
                            return Vec::new();
                        }
                        vec![Cmd::Act(PAct::SettingEdit { key, value: text })]
                    }
                    PromptKind::Secret { name } => {
                        if text.is_empty() {
                            self.toast("值不能为空");
                            return Vec::new();
                        }
                        vec![Cmd::Act(PAct::SecretSet { name, value: text })]
                    }
                    PromptKind::User { name } => {
                        if name.trim().is_empty() {
                            self.toast("名字不能为空");
                            return Vec::new();
                        }
                        let (name, email) = match text.split_once(' ') {
                            Some((name, email)) => (name.to_string(), email.trim().to_string()),
                            None => (name, String::new()),
                        };
                        vec![Cmd::Act(PAct::UserCreate { name, email })]
                    }
                    PromptKind::BotRename(id) => {
                        if text.is_empty() {
                            self.toast("名字不能为空");
                            return Vec::new();
                        }
                        vec![Cmd::Act(PAct::BotRename { id, name: text })]
                    }
                    PromptKind::MemorySearch => {
                        if text.is_empty() {
                            self.toast("请输入关键词");
                            return Vec::new();
                        }
                        let mut encoded = String::new();
                        for byte in text.as_bytes() {
                            match byte {
                                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.'
                                | b'~' => encoded.push(*byte as char),
                                b' ' => encoded.push_str("%20"),
                                other => encoded.push_str(&format!("%{other:02X}")),
                            }
                        }
                        let path = format!("/v1/memories/search?q={encoded}");
                        if let Some((_, panel)) = self.panel.as_mut() {
                            panel.detail = Some(("检索结果".into(), vec!["载入中…".into()]));
                        }
                        vec![Cmd::Detail {
                            path,
                            title: "记忆检索".into(),
                        }]
                    }
                    PromptKind::Search => {
                        self.panel = Some((
                            Kind::Search,
                            Panel {
                                loading: true,
                                ..Panel::default()
                            },
                        ));
                        vec![Cmd::Load {
                            kind: Kind::Search,
                            conv: None,
                            query: Some(text),
                        }]
                    }
                }
            }
            _ => Vec::new(),
        }
    }

    fn on_confirm_key(&mut self, k: KeyEvent) -> Vec<Cmd> {
        match k.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                let Some(confirm) = self.confirm.take() else {
                    return Vec::new();
                };
                vec![Cmd::Act(confirm.act)]
            }
            KeyCode::Char('n') | KeyCode::Esc => {
                self.confirm = None;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn on_panel_key(&mut self, k: KeyEvent, ctrl: bool) -> Vec<Cmd> {
        if ctrl {
            return Vec::new();
        }
        let Some((kind, panel)) = self.panel.as_mut() else {
            return Vec::new();
        };
        let kind = *kind;
        match k.code {
            KeyCode::Esc => {
                if panel.detail.take().is_some() {
                    return Vec::new();
                }
                self.panel = None;
                Vec::new()
            }
            KeyCode::Up => {
                panel.sel = panel.sel.saturating_sub(1);
                Vec::new()
            }
            KeyCode::Down => {
                if panel.sel + 1 < panel.kind_rows.len() {
                    panel.sel += 1;
                }
                Vec::new()
            }
            KeyCode::Enter => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                if let Some(row) = row {
                    if kind == Kind::Search {
                        self.panel = None;
                        return self.open(row.id);
                    }
                    panel.detail = Some((row.title.clone(), row.body.clone()));
                }
                Vec::new()
            }
            KeyCode::Char('r') => vec![Cmd::Load {
                kind,
                conv: self.view.id.clone(),
                query: None,
            }],
            KeyCode::Char('n') if kind == Kind::Bots => self.open_form(crate::panel::Form::new(
                "新建 Bot",
                crate::panel::FormKind::BotCreate,
                &[
                    ("名称", "", ""),
                    ("描述", "", ""),
                    ("人设", "", "留空则用默认"),
                    ("模型", "", "留空用全局模型"),
                ],
            )),
            KeyCode::Char('E') if kind == Kind::Bots => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => {
                        let name = bot_field(&row.title);
                        let desc = row
                            .body
                            .iter()
                            .find_map(|line| line.strip_prefix("描述  "))
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        let start = row
                            .body
                            .iter()
                            .position(|line| line.starts_with("人设："))
                            .map(|i| i + 1)
                            .unwrap_or(row.body.len());
                        let prompt = row.body[start..].join("\n");
                        let prompt = prompt.trim().to_string();
                        self.open_form(crate::panel::Form::new(
                            &format!("编辑 Bot · {name}"),
                            crate::panel::FormKind::BotEdit(row.id),
                            &[
                                ("名称", &name, ""),
                                ("描述", &desc, "留空不改"),
                                ("人设", &prompt, "留空不改"),
                                ("模型", "", "留空不改"),
                            ],
                        ))
                    }
                    None => Vec::new(),
                }
            }
            KeyCode::Char('n') if kind == Kind::Models => self.open_form(crate::panel::Form::new(
                "新建模型档案",
                crate::panel::FormKind::ProfileUpsert,
                &[
                    ("模型", "", "如 cn:deepseek-v4.1-flash"),
                    ("供应商", "custom", "custom / openai / anthropic …"),
                    ("上下文窗口", "128000", "tokens"),
                    ("支持图片", "true", "true / false"),
                ],
            )),
            KeyCode::Char('n') if kind == Kind::Providers => self.open_form(crate::panel::Form::new(
                "新建供应商",
                crate::panel::FormKind::ProviderCreate,
                &[
                    ("名称", "", "如 custom"),
                    ("类型", "custom", "openai / anthropic / custom"),
                    ("模型", "", ""),
                    ("Base URL", "", "https://…/v1"),
                    ("API Key", "", "留空则用服务端密钥"),
                ],
            )),
            KeyCode::Char('E') if kind == Kind::Providers => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("编辑供应商 · {}", row.id),
                        crate::panel::FormKind::ProviderEdit(row.id),
                        &[
                            ("类型", "custom", ""),
                            ("模型", "", ""),
                            ("Base URL", "", ""),
                            ("API Key", "", "留空不改"),
                        ],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('n') if kind == Kind::Jobs => self.open_form(crate::panel::Form::new(
                "新建定时任务",
                crate::panel::FormKind::JobCreate,
                &[
                    ("名称", "", "留空取 prompt 首行"),
                    ("调度", "", "every 30m / in 30m / cron 表达式 / at <ISO>"),
                    ("内容", "", "到点让 Bot 做的事"),
                    ("时区", "", "如 Asia/Shanghai，留空 UTC"),
                ],
            )),
            KeyCode::Char('E') if kind == Kind::Jobs => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("编辑任务 · {}", row.title.trim()),
                        crate::panel::FormKind::JobEdit(row.id),
                        &[
                            ("名称", "", "留空不改"),
                            ("调度", "", "留空不改"),
                            ("内容", "", "留空不改"),
                            ("时区", "", "留空不改"),
                        ],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('E') if kind == Kind::Webhooks => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("编辑 Webhook · {}", row.title.trim()),
                        crate::panel::FormKind::WebhookEdit(row.id),
                        &[
                            ("名称", "", "留空不改"),
                            ("提示模板", "", "留空不改"),
                            ("enabled", "", "true / false，留空不改"),
                        ],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('E') if kind == Kind::Hooks => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("编辑钩子 · {}", row.title.trim()),
                        crate::panel::FormKind::HookEdit(row.id),
                        &[("名称", "", "留空不改"), ("enabled", "", "true / false")],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('E') if kind == Kind::Mcp => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("编辑 MCP · {}", row.title.trim()),
                        crate::panel::FormKind::McpEdit(row.id),
                        &[("名称", "", "留空不改"), ("URL", "", "留空不改")],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('u') if kind == Kind::Jobs => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => vec![Cmd::Detail {
                        path: format!("/v1/jobs/{}/runs", row.id),
                        title: "运行历史".into(),
                    }],
                    None => Vec::new(),
                }
            }
            KeyCode::Char('n') if kind == Kind::Webhooks => self.open_form(crate::panel::Form::new(
                "新建 Webhook",
                crate::panel::FormKind::WebhookCreate,
                &[
                    ("名称", "", ""),
                    ("提示模板", "", "收到请求后交给 Bot 的提示"),
                ],
            )),
            KeyCode::Char('u') if kind == Kind::Webhooks => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => vec![Cmd::Detail {
                        path: format!("/v1/webhooks/{}/deliveries", row.id),
                        title: "投递记录".into(),
                    }],
                    None => Vec::new(),
                }
            }
            KeyCode::Char('n') if kind == Kind::Hooks => self.open_form(crate::panel::Form::new(
                "新建钩子",
                crate::panel::FormKind::HookCreate,
                &[
                    ("名称", "", ""),
                    ("类型", "shell", "shell / http"),
                    ("事件", "pre_command", "逗号分隔，如 pre_command,post_command"),
                    ("命令或地址", "", "shell 填命令，http 填 URL"),
                ],
            )),
            KeyCode::Char('u') if kind == Kind::Hooks => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => vec![Cmd::Detail {
                        path: format!("/v1/lifecycle-hooks/{}/deliveries", row.id),
                        title: "投递记录".into(),
                    }],
                    None => Vec::new(),
                }
            }
            KeyCode::Char('n') if kind == Kind::Mcp => self.open_form(crate::panel::Form::new(
                "添加 MCP 服务器",
                crate::panel::FormKind::McpCreate,
                &[("名称", "", ""), ("URL", "", "http(s) 地址")],
            )),
            KeyCode::Char('u') if kind == Kind::Mcp => vec![Cmd::Detail {
                path: "/v1/mcp/tools".into(),
                title: "MCP 工具".into(),
            }],
            KeyCode::Char('c') if kind == Kind::Mcp => self.open_form(crate::panel::Form::new(
                "手动调用 MCP 工具",
                crate::panel::FormKind::McpCall,
                &[("工具名", "", "mcp__server__tool"), ("参数 JSON", "{}", "")],
            )),
            KeyCode::Char('i') if kind == Kind::Skills => vec![Cmd::Detail {
                path: "/v1/skills/curator".into(),
                title: "技能建议".into(),
            }],
            KeyCode::Char('n') if kind == Kind::Skills => self.open_form(crate::panel::Form::new(
                "新建 / 覆盖技能",
                crate::panel::FormKind::SkillUpsert,
                &[
                    ("名称", "", ""),
                    ("说明", "", "一句话"),
                    ("正文", "", "技能内容（Markdown）"),
                ],
            )),
            KeyCode::Char('E') if kind == Kind::Skills => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("编辑技能 · {}", row.id),
                        crate::panel::FormKind::SkillUpsert,
                        &[
                            ("名称", row.id.trim(), "改名会新建"),
                            ("说明", "", ""),
                            ("正文", "", "整段覆盖"),
                        ],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('s') if kind == Kind::Bots => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => vec![Cmd::Act(PAct::BotSettings(row.id))],
                    None => Vec::new(),
                }
            }
            KeyCode::Char('f') if kind == Kind::Memories => {
                self.prompt = Some(Prompt {
                    label: "检索记忆".into(),
                    ed: Ed::default(),
                    kind: PromptKind::MemorySearch,
                });
                Vec::new()
            }
            KeyCode::Char('n') if kind == Kind::Memories => self.open_form(crate::panel::Form::new(
                "添加记忆",
                crate::panel::FormKind::MemoryAdd,
                &[("内容", "", "值得长期记住的一句话")],
            )),
            KeyCode::Char('n') if kind == Kind::Goals => {
                let conv = self.view.id.clone().unwrap_or_default();
                self.open_form(crate::panel::Form::new(
                    "新建目标",
                    crate::panel::FormKind::GoalCreate,
                    &[("对话 ID", &conv, "默认当前对话"), ("目标", "", "")],
                ))
            }
            KeyCode::Char('n') if kind == Kind::Subagents => self.open_form(crate::panel::Form::new(
                "启动子代理",
                crate::panel::FormKind::SubagentRun,
                &[("目标", "", "一个自包含的任务描述")],
            )),
            KeyCode::Char('p') if kind == Kind::Devices => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        "注册推送",
                        crate::panel::FormKind::DevicePush(row.id),
                        &[("推送 URL / token", "", ""), ("provider", "webhook", "")],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('e') if kind == Kind::Users => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("改角色 · {}", row.title.trim()),
                        crate::panel::FormKind::UserRole(row.id),
                        &[("角色", "admin", "admin / member")],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('i') if kind == Kind::Snapshots => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => vec![Cmd::Act(PAct::SnapshotDiff(row.id))],
                    None => Vec::new(),
                }
            }
            KeyCode::Char('e') if kind == Kind::Memories => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        "编辑记忆",
                        crate::panel::FormKind::MemoryEdit(row.id),
                        &[("内容", &row.title, "整段覆盖")],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('d') if kind == Kind::Credentials => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("删除凭据 · {}", row.id),
                        crate::panel::FormKind::CredentialDelete(row.id),
                        &[("确认输入域名", "", "输入域名后回车删除")],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('e') if kind == Kind::Config => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("修改配置 · {}", row.id),
                        crate::panel::FormKind::ConfigEdit { key: row.id },
                        &[("值", "", "字符串或 JSON")],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('S') if kind == Kind::Bots => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => self.open_form(crate::panel::Form::new(
                        &format!("Bot 设置 JSON · {}", row.title.trim()),
                        crate::panel::FormKind::BotSettings(row.id),
                        &[("settings", "{}", "整段覆盖，键为字符串值")],
                    )),
                    None => Vec::new(),
                }
            }
            KeyCode::Char('n') if kind == Kind::Credentials => self.open_form(crate::panel::Form::new(
                "保存浏览器凭据",
                crate::panel::FormKind::CredentialPut,
                &[
                    ("域名", "", "如 example.com"),
                    ("用户名", "", ""),
                    ("密码", "", "只写不读"),
                ],
            )),
            KeyCode::Char('R') if kind == Kind::Config => {
                self.confirm = Some(Confirm {
                    text: "重启后端服务？正在跑的 turn 会被中断。".into(),
                    act: PAct::ConfigRestart,
                });
                Vec::new()
            }
            KeyCode::Char('R') if kind == Kind::Secrets => {
                self.confirm = Some(Confirm {
                    text: "轮换主密钥？已加密的存量数据会重新加密。".into(),
                    act: PAct::SecretRotate,
                });
                Vec::new()
            }
            KeyCode::Char('c') if kind == Kind::Snapshots => {
                self.confirm = Some(Confirm {
                    text: "现在给工作区打一个快照？".into(),
                    act: PAct::SnapshotCreate,
                });
                Vec::new()
            }
            KeyCode::Char('v') if kind == Kind::Backups => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => vec![Cmd::Act(PAct::BackupVerify(row.id))],
                    None => Vec::new(),
                }
            }
            KeyCode::Char('o') if kind == Kind::Files => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                match row {
                    Some(row) => vec![Cmd::Act(PAct::FileDownload(row.id))],
                    None => Vec::new(),
                }
            }
            KeyCode::Char('m') if kind == Kind::Notifications => {
                let id = panel.kind_rows.get(panel.sel).map(|row| row.id.clone());
                match id {
                    Some(id) => vec![Cmd::Act(PAct::NotifRead(id))],
                    None => Vec::new(),
                }
            }
            KeyCode::Char('a') if kind == Kind::Notifications => {
                self.panel = None;
                vec![Cmd::Act(PAct::NotifReadAll)]
            }
            KeyCode::Char('d') => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                let Some(row) = row else {
                    return Vec::new();
                };
                let act = match kind {
                    Kind::Files => PAct::FileDelete(row.id.clone()),
                    Kind::Notifications => PAct::NotifDelete(row.id.clone()),
                    Kind::Bots => PAct::BotArchive(row.id.clone()),
                    Kind::Devices => PAct::DeviceRevoke(row.id.clone()),
                    Kind::Users => PAct::UserDelete(row.id.clone()),
                    Kind::Skills => PAct::SkillDelete(row.id.clone()),
                    Kind::Memories => PAct::MemoryDelete(row.id.clone()),
                    Kind::Goals => PAct::GoalDelete(row.id.clone()),
                    Kind::Jobs => PAct::JobDelete(row.id.clone()),
                    Kind::Webhooks => PAct::WebhookDelete(row.id.clone()),
                    Kind::Hooks => PAct::HookDelete(row.id.clone()),
                    Kind::Secrets => PAct::SecretDelete(row.id.clone()),
                    Kind::Providers => PAct::ProviderDelete(row.id.clone()),
                    Kind::Mcp => PAct::McpDelete(row.id.clone()),

                    Kind::Models => {
                        let (provider, model) = row
                            .id
                            .strip_prefix("profile:")
                            .map(|model| (String::new(), model.to_string()))
                            .unwrap_or((String::new(), row.id.clone()));
                        let provider = if provider.is_empty() {
                            row.body
                                .iter()
                                .find_map(|line| line.strip_prefix("供应商  ").map(str::to_string))
                                .unwrap_or_default()
                        } else {
                            provider
                        };
                        PAct::ProfileDelete { provider, model }
                    }
                    Kind::Messages => {
                        let Some(conv) = self.view.id.clone() else {
                            return Vec::new();
                        };
                        let Ok(seq) = row.id.parse::<i64>() else {
                            return Vec::new();
                        };
                        PAct::MsgDelete(conv, seq)
                    }
                    _ => return Vec::new(),
                };
                self.confirm = Some(Confirm {
                    text: format!("删除「{}」？", row.title.trim()),
                    act,
                });
                Vec::new()
            }
            KeyCode::Char('g') if kind == Kind::Messages => {
                let Some(conv) = self.view.id.clone() else {
                    return Vec::new();
                };
                let seq = panel
                    .kind_rows
                    .get(panel.sel)
                    .and_then(|row| row.id.parse::<i64>().ok());
                match seq {
                    Some(seq) => vec![Cmd::Act(PAct::MsgRegen(conv, seq))],
                    None => Vec::new(),
                }
            }
            KeyCode::Char('e') => {
                let row = panel.kind_rows.get(panel.sel).cloned();
                let Some(row) = row else {
                    return Vec::new();
                };
                let kind_of_prompt = match kind {
                    Kind::Settings => Some(PromptKind::Setting { key: row.id.clone() }),
                    Kind::Secrets => Some(PromptKind::Secret { name: row.id.clone() }),
                    Kind::Bots => Some(PromptKind::BotRename(row.id.clone())),
                    _ => None,
                };
                match kind_of_prompt {
                    Some(kind_of_prompt) => {
                        let label = match kind {
                            Kind::Settings => format!("{} 的值", row.id),
                            Kind::Secrets => format!("{} 的值", row.id),
                            _ => "新名字".to_string(),
                        };
                        self.prompt = Some(Prompt {
                            label,
                            ed: Ed::default(),
                            kind: kind_of_prompt,
                        });
                    }
                    None => self.toast("这一项不能编辑"),
                }
                Vec::new()
            }
            KeyCode::Char('a') if kind == Kind::Skills => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                vec![Cmd::Act(PAct::SkillArchive(row.id.clone()))]
            }
            KeyCode::Char('x') if kind == Kind::Goals => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                vec![Cmd::Act(PAct::GoalDone(row.id.clone()))]
            }
            KeyCode::Char('x') if kind == Kind::Jobs => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                vec![Cmd::Act(PAct::JobRun(row.id.clone()))]
            }
            KeyCode::Char('s') if kind == Kind::Jobs => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                vec![Cmd::Act(PAct::JobCancel(row.id.clone()))]
            }
            KeyCode::Char('x') if kind == Kind::Webhooks => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                self.confirm = Some(Confirm {
                    text: "轮换这个 Webhook 的签名密钥？外部调用方需要同步更新。".into(),
                    act: PAct::WebhookRotate(row.id.clone()),
                });
                Vec::new()
            }
            KeyCode::Char('x') if kind == Kind::Mcp => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                vec![Cmd::Act(PAct::McpRefresh(row.id.clone()))]
            }
            KeyCode::Char('s') if kind == Kind::Subagents => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                vec![Cmd::Act(PAct::SubagentCancel(row.id.clone()))]
            }
            KeyCode::Char('t') if kind == Kind::Hooks => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                vec![Cmd::Act(PAct::HookTest(row.id.clone()))]
            }
            KeyCode::Char('c') if kind == Kind::Backups => {
                self.confirm = Some(Confirm {
                    text: "现在创建一次备份？".into(),
                    act: PAct::BackupCreate,
                });
                Vec::new()
            }
            KeyCode::Char('c') if kind == Kind::Users => {
                self.prompt = Some(Prompt {
                    label: "名字 [邮箱]".into(),
                    ed: Ed::default(),
                    kind: PromptKind::User { name: String::new() },
                });
                Vec::new()
            }
            KeyCode::Char('R') if kind == Kind::Bots => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                vec![Cmd::Act(PAct::BotRestore(row.id.clone()))]
            }
            KeyCode::Char('R') if kind == Kind::Snapshots => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                self.confirm = Some(Confirm {
                    text: format!("回滚到「{}」？工作区会被覆盖。", row.title.trim()),
                    act: PAct::SnapshotRestore(row.id.clone()),
                });
                Vec::new()
            }
            KeyCode::Char('x') if kind == Kind::Devices => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                self.confirm = Some(Confirm {
                    text: format!("轮换「{}」的令牌？该设备需要重新配对。", row.title.trim()),
                    act: PAct::DeviceRotate(row.id.clone()),
                });
                Vec::new()
            }
            KeyCode::Char('t') if kind == Kind::Files => {
                let Some(row) = panel.kind_rows.get(panel.sel).cloned() else {
                    return Vec::new();
                };
                vec![Cmd::Act(PAct::FileText(row.id))]
            }
            _ => Vec::new(),
        }
    }

    fn on_bot_form_key(&mut self, k: KeyEvent) -> Vec<Cmd> {
        let Some(ed) = self.bot_form.as_mut() else {
            return Vec::new();
        };
        match k.code {
            KeyCode::Esc => {
                self.bot_form = None;
                self.bot_err = None;
                Vec::new()
            }
            KeyCode::Enter => {
                let name = ed.text().trim().to_string();
                if name.is_empty() {
                    self.bot_err = Some("请输入 Bot 名称".to_string());
                    return Vec::new();
                }
                vec![Cmd::CreateBot { name }]
            }
            KeyCode::Backspace => {
                ed.back();
                self.bot_err = None;
                Vec::new()
            }
            KeyCode::Left => {
                ed.left();
                Vec::new()
            }
            KeyCode::Right => {
                ed.right();
                Vec::new()
            }
            KeyCode::Char(c) => {
                ed.insert(&c.to_string());
                self.bot_err = None;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn on_input_key(&mut self, k: KeyEvent, ctrl: bool, alt: bool) -> Vec<Cmd> {
        match k.code {
            KeyCode::Enter => {
                if alt {
                    self.input.insert("\n");
                    return Vec::new();
                }
                self.send()
            }
            KeyCode::Char('j') if ctrl => {
                self.input.insert("\n");
                Vec::new()
            }
            KeyCode::Backspace => {
                if self.input.empty() && !self.files.is_empty() {
                    self.files.pop();
                } else {
                    self.input.back();
                }
                Vec::new()
            }
            KeyCode::Delete => {
                self.input.del();
                Vec::new()
            }
            KeyCode::Left => {
                self.input.left();
                Vec::new()
            }
            KeyCode::Right => {
                self.input.right();
                Vec::new()
            }
            KeyCode::Home => {
                self.input.cur = 0;
                Vec::new()
            }
            KeyCode::End => {
                self.input.cur = self.input.buf.len();
                Vec::new()
            }
            KeyCode::Up => {
                self.hist_prev();
                Vec::new()
            }
            KeyCode::Down => {
                self.hist_next();
                Vec::new()
            }
            KeyCode::Char(c) if !ctrl => {
                self.input.insert(&c.to_string());
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn on_approval_key(&mut self, k: KeyEvent, ctrl: bool) -> Vec<Cmd> {
        let Some(ap) = self.approvals.first().cloned() else {
            self.ap_open = false;
            return Vec::new();
        };
        if !ap.questions.is_empty() {
            if ctrl {
                return match k.code {
                    KeyCode::Char('d') => self.decide("deny"),
                    KeyCode::Char('g') if ap.allow_skip => self.decide("skip"),
                    _ => Vec::new(),
                };
            }
            let idx = self.ap_idx.min(ap.questions.len() - 1);
            let q = &ap.questions[idx];
            let multi = q.multi;
            let has_opts = !q.options.is_empty();
            let opt = |c: char| {
                c.to_digit(10)
                    .map(|d| d as usize - 1)
                    .and_then(|i| q.options.get(i).cloned())
            };
            return match k.code {
                KeyCode::Esc => {
                    self.ap_open = false;
                    Vec::new()
                }
                KeyCode::Enter => self.answer_next(),
                KeyCode::Backspace => {
                    self.ap_ans.back();
                    Vec::new()
                }
                KeyCode::Left => {
                    self.ap_ans.left();
                    Vec::new()
                }
                KeyCode::Right => {
                    self.ap_ans.right();
                    Vec::new()
                }
                KeyCode::Char(c @ '1'..='9') if has_opts && !multi => {
                    match opt(c) {
                        Some(o) if self.ap_ans.text() == o => self.ap_ans.clear(),
                        Some(o) => self.ap_ans.set(&o),
                        None => self.ap_ans.insert(&c.to_string()),
                    }
                    Vec::new()
                }
                KeyCode::Char(c @ '1'..='9') if has_opts && multi => {
                    if let Some(o) = opt(c) {
                        let mut cur: Vec<String> = self
                            .ap_ans
                            .text()
                            .split(['、', ',', '，'])
                            .map(|v| v.trim().to_string())
                            .filter(|v| !v.is_empty())
                            .collect();
                        match cur.iter().position(|v| v == &o) {
                            Some(i) => {
                                cur.remove(i);
                            }
                            None => cur.push(o),
                        }
                        self.ap_ans.set(&cur.join("、"));
                    } else {
                        self.ap_ans.insert(&c.to_string());
                    }
                    Vec::new()
                }
                KeyCode::Char(c) => {
                    self.ap_ans.insert(&c.to_string());
                    Vec::new()
                }
                _ => Vec::new(),
            };
        }
        match k.code {
            KeyCode::Esc => {
                self.ap_open = false;
                Vec::new()
            }
            KeyCode::Enter | KeyCode::Char('y') => self.decide("allow_once"),
            KeyCode::Char('s') => self.decide("allow_always"),
            KeyCode::Char('n') => self.decide("deny"),
            _ => Vec::new(),
        }
    }

    fn reset_ap_form(&mut self) {
        self.ap_ans.clear();
        self.ap_idx = 0;
        self.ap_prev.clear();
    }

    fn answer_next(&mut self) -> Vec<Cmd> {
        let n = self
            .approvals
            .first()
            .map(|ap| ap.questions.len())
            .unwrap_or(0);
        if self.ap_idx + 1 >= n {
            return self.decide("allow_once");
        }
        let cur = self.ap_ans.text().trim().to_string();
        if self.ap_prev.len() > self.ap_idx {
            self.ap_prev[self.ap_idx] = cur;
        } else {
            self.ap_prev.push(cur);
        }
        self.ap_idx += 1;
        self.ap_ans.clear();
        Vec::new()
    }

    fn decide(&mut self, decision: &str) -> Vec<Cmd> {
        let Some(ap) = self.approvals.first().cloned() else {
            self.ap_open = false;
            return Vec::new();
        };
        let ask = !ap.questions.is_empty();
        let answer = if ask && matches!(decision, "allow_once" | "allow_always") {
            let mut texts = self.ap_prev.clone();
            while texts.len() < ap.questions.len() {
                texts.push(String::new());
            }
            let cur = self.ap_ans.text().trim().to_string();
            if self.ap_idx < texts.len() {
                texts[self.ap_idx] = cur;
            }
            if texts.iter().all(|t| t.is_empty()) {
                self.toast("请先回答");
                return Vec::new();
            }
            if ap.questions.len() == 1 && !ap.questions[0].multi {
                Some(texts[0].clone())
            } else {
                let entries: Vec<Value> = ap
                    .questions
                    .iter()
                    .zip(texts.iter())
                    .map(|(q, t)| {
                        if !q.multi {
                            return Value::String(t.clone());
                        }
                        let parts: Vec<Value> = t
                            .split(['、', ',', '，'])
                            .map(|v| v.trim())
                            .filter(|v| !v.is_empty())
                            .map(|v| Value::String(v.to_string()))
                            .collect();
                        if parts.is_empty() {
                            Value::Null
                        } else {
                            Value::Array(parts)
                        }
                    })
                    .collect();
                Some(
                    serde_json::json!({ "answers": entries })
                        .to_string(),
                )
            }
        } else {
            None
        };
        self.approvals.remove(0);
        self.ap_done.insert(ap.id.clone());
        self.ap_ans.clear();
        self.ap_idx = 0;
        self.ap_prev.clear();
        if self.approvals.is_empty() {
            self.ap_open = false;
        }
        vec![Cmd::Decide {
            id: ap.id,
            decision: decision.to_string(),
            answer,
        }]
    }

    fn submit_pair(&mut self) -> Vec<Cmd> {
        if self.pair.busy {
            return Vec::new();
        }
        let mut server = self.pair.server.text().trim().to_string();
        if server.is_empty() {
            self.pair.err = Some("请输入服务器地址".to_string());
            self.pair.focus = 0;
            return Vec::new();
        }
        let code = self.pair.code.text().trim().to_string();
        if code.is_empty() {
            self.pair.err = Some("请输入配对码".to_string());
            self.pair.focus = 1;
            return Vec::new();
        }
        if !server.starts_with("http://") && !server.starts_with("https://") {
            server = format!("http://{server}");
        }
        self.server = server.trim_end_matches('/').to_string();
        self.pair.busy = true;
        self.pair.err = None;
        vec![Cmd::Pair {
            server: self.server.clone(),
            code,
        }]
    }

    fn send(&mut self) -> Vec<Cmd> {
        if !self.files.is_empty() {
            if self.files.iter().any(|f| f.err.is_some()) {
                let err = self
                    .files
                    .iter()
                    .find_map(|f| f.err.clone())
                    .unwrap_or_default();
                self.toast(err);
                return Vec::new();
            }
            if self.files.iter().any(|f| !f.ready()) {
                self.toast("文件还在上传");
                return Vec::new();
            }
        }
        let mut text = self.input.text();
        let attachments: Vec<String> = self.files.iter().map(|f| f.id.clone()).collect();
        if text.trim().is_empty() && !attachments.is_empty() {
            text = if attachments.len() > 1 {
                "看一下这几张图".to_string()
            } else {
                "看一下这张图".to_string()
            };
        }
        if text.trim().is_empty() {
            return Vec::new();
        }
        if self.files.is_empty() {
            let candidate = text
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .trim()
                .to_string();
            if !candidate.contains('\n') && std::path::Path::new(&candidate).is_file() {
                self.input.clear();
                self.send_after_upload = true;
                return vec![self.attach_one(&candidate)];
            }
        }
        let Some(conv) = self.view.id.clone() else {
            self.pending = Some(text);
            self.input.clear();
            self.files.clear();
            return vec![Cmd::NewChat {
                bot: self.bot.clone(),
            }];
        };
        self.input.clear();
        self.files.clear();
        self.hist.push(text.clone());
        self.hpos = None;
        self.last_sent = Some(text.clone());
        self.sending = true;
        self.scroll = 0;
        vec![Cmd::Send {
            conv,
            text,
            cid: uuid::Uuid::new_v4().to_string(),
            attachments,
        }]
    }

    fn attach_one(&mut self, path: &str) -> Cmd {
        let name = std::path::Path::new(path)
            .file_name()
            .map(|v| v.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string());
        let token = uuid::Uuid::new_v4().to_string();
        self.files.push(FileUp {
            token: token.clone(),
            id: String::new(),
            name,
            err: None,
        });
        Cmd::Upload {
            token,
            path: path.to_string(),
        }
    }

    fn attach_paths(&mut self, raw: &str) -> Option<Vec<Cmd>> {
        let mut cmds = Vec::new();
        for line in raw.lines() {
            let path = line.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            if path.is_empty() {
                continue;
            }
            let p = std::path::Path::new(path);
            if !p.is_file() {
                return None;
            }
            cmds.push(self.attach_one(path));
        }
        if cmds.is_empty() { None } else { Some(cmds) }
    }

    fn cancel_turn(&mut self) -> Vec<Cmd> {
        let Some(turn) = self.view.turn.clone() else {
            return Vec::new();
        };
        self.view.turn = None;
        self.view.turn_start = None;
        vec![Cmd::Cancel { turn }]
    }

    fn maybe_load_older(&mut self) -> Vec<Cmd> {
        let near_top = self.scroll as usize + 40 >= self.prev_lines;
        if !self.view.more_older || self.view.loading || !near_top {
            return Vec::new();
        }
        self.view.loading = true;
        let Some(conv) = self.view.id.clone() else {
            return Vec::new();
        };
        vec![Cmd::Older {
            conv,
            before: self.view.first_seq,
        }]
    }

    fn open(&mut self, conv: String) -> Vec<Cmd> {
        if let Some(chat) = self.chats.iter().find(|c| c.id == conv) {
            if !chat.bot_id.is_empty() {
                self.bot = chat.bot_id.clone();
            }
        }
        let gen = self.view.gen + 1;
        self.view = View {
            id: Some(conv.clone()),
            loading: true,
            gen,
            ..View::default()
        };
        self.scroll = 0;
        self.prev_lines = 0;
        vec![Cmd::Open { conv }]
    }

    fn hist_prev(&mut self) {
        if self.hist.is_empty() {
            return;
        }
        let idx = match self.hpos {
            None => self.hist.len() - 1,
            Some(i) => i.saturating_sub(1),
        };
        self.hpos = Some(idx);
        let text = self.hist[idx].clone();
        self.input.set(&text);
    }

    fn hist_next(&mut self) {
        let Some(i) = self.hpos else {
            return;
        };
        if i + 1 >= self.hist.len() {
            self.hpos = None;
            self.input.clear();
            return;
        }
        self.hpos = Some(i + 1);
        let text = self.hist[i + 1].clone();
        self.input.set(&text);
    }

    fn absorb(&mut self, row: Row) {
        if row.streaming && row.text.trim().is_empty() {
            self.view.rows.retain(|r| r.id != row.id);
            return;
        }
        if row.seq > self.view.last_seq {
            self.view.last_seq = row.seq;
        }
        let seq = row.seq;
        if let Some(existing) = self.view.rows.iter_mut().find(|r| r.id == row.id) {
            let keep_local = existing.streaming && existing.text.len() > row.text.len();
            if !keep_local {
                existing.text = row.text;
                existing.streaming = row.streaming;
            }
            if seq > 0 {
                existing.seq = seq;
            }
        } else {
            self.view.rows.push(row);
        }
        if seq > 0 {
            self.view
                .rows
                .sort_by_key(|r| if r.seq == 0 { i64::MAX } else { r.seq });
        }
    }

    fn set_turn(&mut self, turn: Option<String>) {
        if turn.is_some() && self.view.turn.is_none() {
            self.view.turn_start = Some(Instant::now());
        }
        if turn.is_none() {
            self.view.turn_start = None;
            self.view
                .rows
                .retain(|r| !(r.streaming && r.text.trim().is_empty()));
        }
        self.view.turn = turn;
    }

    fn on_poll(&mut self, v: Value) -> Vec<Cmd> {
        self.booted = true;
        if let Some(seq) = v.get("last_seq").and_then(Value::as_i64) {
            self.last_seq = self.last_seq.max(seq);
        }
        if let Some(list) = v.get("approvals") {
            let had = !self.approvals.is_empty();
            self.approvals = self.keep_aps(api::parse_approvals(Some(list)));
            if !self.approvals.is_empty() && !had {
                self.ap_open = true;
                self.reset_ap_form();
            }
        }
        if let (Some(msgs), Some(conv)) = (
            v.get("messages").and_then(Value::as_array),
            self.view.id.clone(),
        ) {
            for m in msgs {
                if m.get("conversation_id").and_then(Value::as_str) == Some(conv.as_str()) {
                    self.absorb(api::row_of(m));
                }
            }
        }
        let mut active = None;
        if let (Some(turns), Some(conv)) = (
            v.get("turns").and_then(Value::as_array),
            self.view.id.clone(),
        ) {
            for t in turns {
                if t.get("conversation_id").and_then(Value::as_str) == Some(conv.as_str()) {
                    let status = t.get("status").and_then(Value::as_str).unwrap_or_default();
                    if matches!(status, "queued" | "running" | "waiting_approval") {
                        active = t.get("id").and_then(Value::as_str).map(str::to_string);
                    }
                }
            }
        }
        if self.view.turn.is_some() && active.is_none() {
            self.set_turn(None);
        } else if active.is_some() {
            self.set_turn(active);
        }
        vec![Cmd::Chats]
    }

    fn on_ws(&mut self, frame: WsIn) -> Vec<Cmd> {
        match frame {
            WsIn::Hello { truncated } => {
                self.live = true;
                if !self.booted || truncated {
                    self.last_boot = Instant::now();
                    self.booted = false;
                    return vec![Cmd::Boot];
                }
                Vec::new()
            }
            WsIn::Down => {
                self.live = false;
                Vec::new()
            }
            WsIn::Delta {
                turn,
                message_id,
                text,
            } => {
                if let Some(row) = self.view.rows.iter_mut().find(|r| r.id == message_id) {
                    row.text.push_str(&text);
                    row.streaming = true;
                } else if self.view.turn.as_deref() == Some(turn.as_str()) {
                    self.view.rows.push(Row {
                        seq: 0,
                        id: message_id,
                        role: "assistant".to_string(),
                        text,
                        streaming: true,
                    });
                }
                Vec::new()
            }
            WsIn::Event {
                seq,
                kind,
                conv,
                turn,
                payload,
            } => self.on_event(seq, kind, conv, turn, payload),
        }
    }

    fn on_event(
        &mut self,
        seq: i64,
        kind: String,
        conv: String,
        turn: String,
        payload: Value,
    ) -> Vec<Cmd> {
        if seq > self.last_seq {
            self.last_seq = seq;
        }
        let mine = self.view.id.as_deref() == Some(conv.as_str());
        let mut cmds = Vec::new();
        match kind.as_str() {
            "approval.requested" | "approval.decided" => cmds.push(Cmd::ApList),
            "conversation.created" | "conversation.updated" | "conversation.deleted"
            | "conversation.archived" => cmds.push(Cmd::Chats),
            "turn.created" => {
                if mine {
                    self.view.acts.clear();
                    self.set_turn(Some(turn));
                }
            }
            "turn.started" => {
                if mine {
                    self.set_turn(Some(turn));
                }
            }
            "turn.waiting_approval" => {
                if mine {
                    self.set_turn(Some(turn));
                }
                cmds.push(Cmd::ApList);
            }
            "turn.completed" | "turn.cancelled" | "turn.interrupted" => {
                if mine {
                    self.set_turn(None);
                    self.view.acts.clear();
                    cmds.push(Cmd::Tail {
                        conv,
                        after: self.view.last_seq,
                    });
                }
                cmds.push(Cmd::Chats);
            }
            "turn.failed" => {
                if mine {
                    self.set_turn(None);
                    self.view.acts.clear();
                    cmds.push(Cmd::Tail {
                        conv,
                        after: self.view.last_seq,
                    });
                }
                let err = payload
                    .get("error")
                    .and_then(Value::as_str)
                    .or_else(|| payload.get("message").and_then(Value::as_str))
                    .unwrap_or("执行失败");
                self.toast(text::one_line(err, 80));
            }
            "message.created" | "message.deleted" | "message.regenerated" => {
                if mine {
                    if kind == "message.deleted" {
                        self.view.rows.retain(|r| r.id != field(&payload, "id"));
                    }
                    cmds.push(Cmd::Tail {
                        conv,
                        after: self.view.last_seq,
                    });
                }
            }
            "tool.started" => {
                if mine {
                    let tool = field(&payload, "tool");
                    let tool = if tool.is_empty() { "tool".to_string() } else { tool };
                    let arg = summary(&payload, &["command", "path", "query", "url", "args", "input"]);
                    self.view.acts.push(Act {
                        tool,
                        arg,
                        done: false,
                        ok: true,
                    });
                }
            }
            "tool.finished"
                if mine => {
                    if let Some(act) = self.view.acts.iter_mut().find(|a| !a.done) {
                        act.done = true;
                        act.ok = !payload
                            .get("is_error")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                    }
                }
            _ => {}
        }
        cmds
    }
}

fn wrong_server(e: &api::E) -> bool {
    matches!(e.status, Some(404) | Some(405))
}

pub fn field(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn summary(payload: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(v) = payload.get(*key) {
            let raw = match v {
                Value::String(s) => s.clone(),
                Value::Null => continue,
                other => other.to_string(),
            };
            if !raw.trim().is_empty() {
                return text::one_line(&raw, 72);
            }
        }
    }
    String::new()
}
