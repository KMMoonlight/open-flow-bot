use super::{OperationRisk, sensitive_path};
use regex::Regex;
use std::sync::LazyLock;

fn stages(command: &str) -> Option<Vec<Vec<String>>> {
    let mut stages = vec![];
    let mut args = vec![];
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        if matches!(c, '\n' | '\r' | '\0') {
            return None;
        }
        if quote == Some(c) {
            quote = None;
        } else if quote == Some('\'') {
            word.push(c);
        } else if c == '\\' {
            let escaped = chars.next()?;
            if matches!(escaped, '\n' | '\r') {
                return None;
            }
            if quote.is_some() && !matches!(escaped, '"' | '$' | '`' | '\\') {
                word.push('\\');
            }
            word.push(escaped);
            started = true;
        } else if matches!(c, '$' | '`') {
            return None;
        } else if quote.is_some() {
            word.push(c);
        } else if matches!(c, '\'' | '"') {
            started = true;
            quote = Some(c);
        } else if matches!(c, ' ' | '\t' | '|') {
            if started {
                args.push(std::mem::take(&mut word));
                started = false;
            }
            if c == '|' {
                if args.is_empty() {
                    return None;
                }
                stages.push(std::mem::take(&mut args));
            }
        } else if ";&<>(){}#".contains(c) {
            return None;
        } else {
            word.push(c);
            started = true;
        }
    }
    if started {
        args.push(word);
    }
    if quote.is_some() || args.is_empty() {
        return None;
    }
    stages.push(args);
    Some(stages)
}

fn program(binary: &str) -> &str {
    binary
        .strip_prefix("/usr/bin/")
        .or_else(|| binary.strip_prefix("/bin/"))
        .unwrap_or(binary)
}

pub(crate) fn environment_probe(command: &str) -> bool {
    stages(command).is_some_and(|parts| {
        matches!(program(&parts[0][0]), "env" | "printenv")
            && parts[0][1..]
                .iter()
                .all(|s| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            && (parts[0].len() == 1 || program(&parts[0][0]) == "printenv")
    })
}

fn read(stage: &[String]) -> bool {
    let args = &stage[1..];
    match program(&stage[0]) {
        "echo" | "pwd" | "whoami" | "cat" | "ls" | "head" | "tail" | "wc" | "cut" | "grep"
        | "egrep" | "fgrep" | "tr" | "stat" | "du" | "df" | "uname" | "which" => true,
        "sort" => args.iter().all(|a| {
            !a.starts_with('-')
                || matches!(
                    a.as_str(),
                    "-n" | "-r"
                        | "-u"
                        | "-nr"
                        | "-rn"
                        | "-h"
                        | "-f"
                        | "--numeric-sort"
                        | "--reverse"
                        | "--unique"
                        | "--"
                )
        }),
        "printf" => !args.iter().any(|a| a.starts_with("-v")),
        "sed" => {
            static SUBSTITUTE: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"^s/[^/\\\r\n]*/[^/\\\r\n]*/[gIp0-9]*$").unwrap());
            matches!(args, [script] if SUBSTITUTE.is_match(script))
        }
        _ => false,
    }
}

pub(super) fn classify(command: &str) -> Option<OperationRisk> {
    use OperationRisk::*;
    let parts = stages(command)?;
    for stage in &parts {
        let binary = program(&stage[0]);
        if matches!(binary, "env" | "printenv")
            || !matches!(binary, "echo" | "printf")
                && stage[1..].iter().any(|s| {
                    s.split('=').any(|v| {
                        sensitive_path(v) || v.contains("/etc/shadow") || v.ends_with("/environ")
                    })
                })
        {
            return Some(High("命令可能读取凭证、私钥或环境变量。"));
        }
    }
    if parts.iter().all(|stage| read(stage)) {
        return Some(Low);
    }
    if parts.iter().any(|stage| {
        matches!(
            program(&stage[0]),
            "sort" | "uniq" | "awk" | "gawk" | "mawk"
        ) && !super::smart_command_allowed(command)
    }) {
        return Some(High("命令可能执行其他程序、覆盖文件或更改外部状态。"));
    }
    if parts
        .iter()
        .any(|stage| program(&stage[0]) == "sed" && !read(stage))
    {
        return Some(High("sed 脚本可能读写文件或运行命令。"));
    }
    if parts.len() > 1 && !super::smart_command_allowed(command) {
        return Some(High("管道中包含未确认用途的程序。"));
    }
    None
}
