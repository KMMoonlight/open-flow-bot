use std::path::PathBuf;

#[derive(Clone, Default)]
pub struct Conf {
    pub server: String,
    pub token: String,
    pub name: String,
}

pub fn path() -> PathBuf {
    if let Ok(p) = std::env::var("WENCY_TUI_CONFIG") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var("HOME").ok().map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("wency-tui").join("config")
}

pub fn load() -> Conf {
    let mut conf = Conf::default();
    let Ok(text) = std::fs::read_to_string(path()) else {
        return conf;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim().to_string();
        match k.trim() {
            "server" => conf.server = v,
            "token" => conf.token = v,
            "name" => conf.name = v,
            _ => {}
        }
    }
    conf
}

pub fn save(conf: &Conf) -> std::io::Result<()> {
    let p = path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let body = format!("server={}\ntoken={}\nname={}\n", conf.server, conf.token, conf.name);
    std::fs::write(&p, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}
