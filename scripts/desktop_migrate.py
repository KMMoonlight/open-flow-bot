import argparse
import contextlib
import fcntl
import hashlib
import json
import os
import re
import shutil
import sqlite3
import stat
import sys
import tempfile
import uuid
from pathlib import Path
from urllib.parse import urlsplit


VERSION = 1
TERMINAL_STATUSES = ("completed","cancelled","failed","interrupted")
TERMINAL = str(TERMINAL_STATUSES)
PRIVATE = """SELECT t.id FROM bot_teams t WHERE t.user_id=:user AND t.chat_id IS NULL
    AND NOT EXISTS(SELECT 1 FROM team_people p WHERE p.team_id=t.id)"""
VISIBLE = f"""SELECT m.seq FROM messages m JOIN conversations c ON c.id=m.conversation_id
    WHERE c.user_id=:user AND m.role IN ('user','assistant') AND m.draft_content IS NULL
    AND (m.turn_id IS NULL OR EXISTS (SELECT 1 FROM turns r WHERE r.id=m.turn_id
    AND r.user_id=:user AND r.conversation_id=c.id AND r.status IN {TERMINAL}))"""

TABLES = {
    "bots": ("id name description system_prompt created_at updated_at archived_at", "user_id=:user"),
    "conversations": ("id bot_id title created_at updated_at archived_at pinned_at", "user_id=:user"),
    "turns": ("id conversation_id bot_id status created_at started_at finished_at input_tokens output_tokens total_tokens cost_usd origin",
              f"user_id=:user AND status IN {TERMINAL}"),
    "messages": ("seq id conversation_id turn_id role content created_at", f"seq IN ({VISIBLE})"),
    "files": ("id name mime size sha256 created_at", "user_id=:user"),
    "message_attachments": ("message_seq file_id position", f"message_seq IN ({VISIBLE})"),
    "memories": ("id bot_id content source source_conversation_id created_at updated_at revision valid_from expires_at",
                 "user_id=:user"),
    "skill_installations": ("id bot_id revision pinned changed_at", "user_id=:user"),
    "skill_releases": ("skill_id version document",
                       "skill_id IN (SELECT id FROM skill_installations WHERE user_id=:user)"),
    "jobs": ("id bot_id name schedule kind timezone prompt conversation_id skills_json last_run_at last_status created_at updated_at idle_only",
             "user_id=:user AND command IS NULL"),
    "bot_teams": ("id name coordinator_id allow_files revision created_at updated_at", f"id IN ({PRIVATE})"),
    "team_members": ("team_id bot_id display_name role enabled allow_files joined_at", f"team_id IN ({PRIVATE})"),
    "team_messages": ("seq id team_id role author_id display_name content mentions_json files_json quotes_json created_at",
                      f"team_id IN ({PRIVATE})"),
    "team_sessions": ("id team_id bot_id message_id created_at", f"team_id IN ({PRIVATE})"),
    "team_assignments": ("id team_id session_id display_name role status response_id provider model input_tokens output_tokens cost_usd estimated created_at started_at finished_at",
                         f"user_id=:user AND team_id IN ({PRIVATE}) AND status NOT IN ('queued','running')"),
}
OWNED = {"bots", "conversations", "turns", "files", "memories", "jobs", "skill_installations",
         "bot_teams", "team_assignments"}
KEYS = {"message_attachments": ("message_seq", "file_id"), "skill_releases": ("skill_id", "version"),
        "team_members": ("team_id", "bot_id")}
BLOCKERS = {
    "unfinished_turns": f"SELECT count(*) FROM turns WHERE user_id=:user AND status NOT IN {TERMINAL}",
    "pending_approvals": """SELECT count(*) FROM approvals a JOIN turns t ON t.id=a.turn_id
                            WHERE t.user_id=:user AND a.status='pending'""",
    "queued_messages": """SELECT count(*) FROM queue_items q JOIN conversations c ON c.id=q.conversation_id
                          WHERE c.user_id=:user AND q.finished_at IS NULL""",
    "running_jobs": """SELECT count(*) FROM jobs j WHERE user_id=:user AND
        (last_status='running' OR EXISTS (SELECT 1 FROM job_runs r WHERE r.job_id=j.id
         AND r.status IN ('running','queued') AND r.finished_at IS NULL))""",
    "active_assignments": f"""SELECT count(*) FROM team_assignments WHERE user_id=:user AND team_id IN ({PRIVATE})
                              AND status IN ('queued','running')""",
}


class MigrationError(Exception):
    pass


def require(test, message):
    if not test:
        raise MigrationError(message)


def encode(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False).encode()


def digest(value):
    return hashlib.sha256(encode(value)).hexdigest()


def identity(server, user):
    url = urlsplit(server)
    require(url.scheme in ("https", "http") and url.hostname and not url.username and not url.password
            and not url.query and not url.fragment, "请使用桌面端保存的服务器地址，勿包含凭证或查询参数")
    require(re.fullmatch(r"[A-Za-z0-9_-]{1,128}", user), "账号 ID 与存储目录格式不符")
    return {"source_instance": server, "account": user}


def checked(path):
    path = Path(path).absolute()
    require(".." not in path.parts, "路径含有上级目录")
    for part in (*path.parents, path):
        require(not part.is_symlink(), f"路径含符号链接 {part}")
    return path


def directory(path):
    path = checked(path)
    path.mkdir(parents=True, exist_ok=True, mode=0o700)
    require(path.is_dir(), f"无效目录 {path}")
    return path


def regular(path):
    path = checked(path)
    info = path.stat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, f"需要独立的普通文件 {path}")
    return path


@contextlib.contextmanager
def reader(path):
    path = regular(path)
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(fd, "rb") as stream:
        require(os.fstat(fd).st_nlink == 1, "文件不允许硬链接")
        yield stream


def checksum(path):
    with reader(path) as f:
        h = hashlib.sha256()
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
        return h.hexdigest()


def sync_dir(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


@contextlib.contextmanager
def atomic_file(path):
    path = checked(path)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        tmp = Path(out.name)
        try:
            yield out
            out.flush()
            os.fsync(out.fileno())
            out.close()
            os.replace(tmp, path)
            sync_dir(path.parent)
        finally:
            tmp.unlink(missing_ok=True)


def blob_metadata(row):
    sha, name, size = row["sha256"], row["name"], row["size"]
    require(re.fullmatch(r"[0-9a-f]{64}", sha) and isinstance(size, int) and size >= 0,
            "文件摘要或大小格式不符")
    require(name not in ("", ".", "..") and "/" not in name and "\\" not in name
            and all(ord(c) >= 32 for c in name), "附件名包含路径或控制字符")
    return sha, size


def copy_blob(row, source, target=None):
    sha, size = blob_metadata(row)
    src = regular(source / sha)
    require(src.stat().st_size == size, f"文件大小不符 {sha}")
    if target is None or (target / sha).exists():
        require(checksum(src) == sha, f"文件摘要不符 {sha}")
        if target is not None:
            require(checksum(target / sha) == sha, f"目标同名文件不一致 {sha}")
        return
    with reader(src) as inp, atomic_file(target / sha) as out:
        h = hashlib.sha256()
        for chunk in iter(lambda: inp.read(1024 * 1024), b""):
            out.write(chunk)
            h.update(chunk)
        require(h.hexdigest() == sha and out.tell() == size, f"文件摘要不符 {sha}")


@contextlib.contextmanager
def database(path, writable=False):
    path = regular(path)
    for suffix in ("-wal", "-shm", "-journal"):
        sidecar = checked(str(path) + suffix)
        if sidecar.exists():
            regular(sidecar)
    mode = "rw" if writable else "ro"
    with contextlib.closing(sqlite3.connect(path.as_uri() + "?mode=" + mode, uri=True, timeout=2)) as db:
        db.row_factory = sqlite3.Row
        db.execute("PRAGMA foreign_keys=ON")
        if not writable:
            db.execute("PRAGMA query_only=ON")
            db.execute("BEGIN")
        yield db


def validate_db(db):
    require(db.execute("PRAGMA quick_check").fetchone()[0] == "ok", "SQLite 完整性检查失败")
    require(db.execute("PRAGMA foreign_key_check").fetchone() is None, "SQLite 中存在失效外键")


def scan(db, account):
    user = account["account"]
    require(db.execute("SELECT 1 FROM users WHERE id=?", (user,)).fetchone(), "源账号不存在")
    result = dict(account, version=VERSION)
    result["counts"] = {table: db.execute(f"SELECT count(*) FROM {table} WHERE {where}", {"user": user}).fetchone()[0]
                        for table, (_, where) in TABLES.items()}
    result["blockers"] = {key: db.execute(sql, {"user": user}).fetchone()[0] for key, sql in BLOCKERS.items()}
    def number(sql):
        return db.execute(sql, {"user": user}).fetchone()[0]
    result["blob_bytes"] = number("SELECT coalesce(sum(size),0) FROM (SELECT DISTINCT sha256,size FROM files WHERE user_id=:user)")
    result["shared_groups"] = number(f"""SELECT count(*) FROM bot_teams t WHERE t.chat_id IS NULL AND
        t.id NOT IN ({PRIVATE}) AND (t.user_id=:user OR EXISTS (SELECT 1 FROM team_people p WHERE p.team_id=t.id AND p.user_id=:user))""")
    result["enabled_jobs"] = number("SELECT count(*) FROM jobs WHERE user_id=:user AND enabled")
    result["interrupted_turns"] = number("SELECT count(*) FROM turns WHERE user_id=:user AND status='interrupted'")
    result["excluded_command_jobs"] = number("SELECT count(*) FROM jobs WHERE user_id=:user AND command IS NOT NULL")
    result["excluded_messages"] = number("SELECT count(*) FROM messages m JOIN conversations c ON m.conversation_id=c.id WHERE c.user_id=:user") - result["counts"]["messages"]
    result["historical_usage"] = dict(db.execute(f"""SELECT coalesce(sum(input_tokens),0) AS input,
        coalesce(sum(output_tokens),0) AS output,coalesce(sum(cost_usd),0) AS usd
        FROM turns WHERE user_id=:user AND status IN {TERMINAL}""", {"user":user}).fetchone())
    return result


def export(source, files, account, package=None):
    user = account["account"]
    with database(source) as db:
        result = scan(db, account)
        if package is None:
            return result
        require(not any(result["blockers"].values()), f"请先核对未完成任务 {result['blockers']}")
        package = directory(package)
        marker = package / "export.json"
        if not any(package.iterdir()):
            with atomic_file(marker) as out:
                out.write(encode(result))
        require(marker.exists(), "请为当前账号选择空的导出目录")
        with reader(marker) as existing_marker:
            require(json.load(existing_marker) == result, "导出目录属于其他快照或账号，请另选空目录")
        require(all(file.name in {"export.json","manifest.json","rows.jsonl","blobs"} for file in package.iterdir()),
                "导出目录含其他文件，请另选空目录")
        blobs = directory(package / "blobs")
        expected_blobs = {row[0] for row in db.execute("SELECT DISTINCT sha256 FROM files WHERE user_id=?", (user,))}
        require(all(p.name in expected_blobs for p in blobs.iterdir()), "导出目录含其他版本的附件，请另选空目录")
        original = checked(files) / user
        if (package / "manifest.json").exists():
            prior = manifest(package, account)
            require(all(prior.get(k) == v for k,v in result.items()), "源清单已变化，请另选空目录")
        h = hashlib.sha256()
        with atomic_file(package / "rows.jsonl") as output:
            for table, (fields, where) in TABLES.items():
                cols = ",".join(fields.split())
                order = "seq" if "seq" in fields.split() else ",".join(KEYS.get(table, ("id",)))
                query = db.execute(f"SELECT {cols} FROM {table} WHERE {where} ORDER BY {order}", {"user": user})
                while rows := query.fetchmany(256):
                    for item in rows:
                        row = dict(item)
                        if table == "files":
                            copy_blob(row, original, blobs)
                        line = encode([table,row]) + b"\n"
                        h.update(line)
                        output.write(line)
            result["rows_sha256"] = h.hexdigest()
            result["migration_id"] = digest(result)
            if (package / "manifest.json").exists():
                require(prior == result, "源数据已变化，请另选空目录")
        with atomic_file(package / "manifest.json") as destination:
            destination.write(encode(result))
        return result


def manifest(package, account, expected=None):
    with reader(package / "manifest.json") as f:
        data = json.load(f)
    mid = data.pop("migration_id")
    require(mid == digest(data) and data["version"] == VERSION, "迁移清单格式或摘要不符")
    require(all(data[k] == v for k, v in account.items()), "源实例或账号不匹配")
    require(not expected or mid == expected, "迁移 ID 与导出回执不匹配")
    require(set(data["counts"]) == set(TABLES), "迁移清单范围不匹配")
    data["migration_id"] = mid
    return data


def records(package, meta):
    counts = dict.fromkeys(TABLES, 0)
    h = hashlib.sha256()
    with reader(package / "rows.jsonl") as f:
        for line in f:
            h.update(line)
            table, row = json.loads(line)
            require(table in TABLES and set(row) == set(TABLES[table][0].split()), "存在未经允许的数据字段")
            counts[table] += 1
            yield table, row
    require(h.hexdigest() == meta["rows_sha256"] and counts == meta["counts"], "数据摘要或记录数不符")


def key(table, row):
    columns = KEYS.get(table, ("id",))
    values = [row[k] for k in columns]
    require(all(isinstance(v, (str, int)) and str(v) for v in values), f"无效主键 {table}")
    return encode(values).decode()


def mapped(db, table, *ids):
    if not ids or ids[0] is None:
        return None
    item = db.execute("SELECT local_id FROM desktop_import_rows WHERE source_type=? AND source_id=?",
                      (table, encode(ids).decode())).fetchone()
    require(item, f"缺少本账号授权的关联记录 {table}")
    return json.loads(item[0])[0]


def localize(db, table, original, files, account):
    row = original.copy()
    if table in OWNED:
        row["user_id"] = "default"
    if table == "bots" and row["id"] == "default":
        row["id"] = digest([account, "default"])[:32]
    if "bot_id" in row:
        row["bot_id"] = mapped(db, "bots", row["bot_id"])
    if "conversation_id" in row:
        mapped(db, "conversations", row["conversation_id"])
    if "team_id" in row:
        mapped(db, "bot_teams", row["team_id"])
    if table == "turns":
        require(row["status"] in TERMINAL_STATUSES, "回合尚未结束")
    elif table == "messages":
        require(row["role"] in ("user", "assistant"), "消息角色不符")
        mapped(db, "turns", row["turn_id"])
        row.pop("seq")
    elif table == "files":
        sha, _ = blob_metadata(row)
        row["path"] = str(files / sha)
    elif table == "message_attachments":
        mapped(db,"files",row["file_id"])
        msg = db.execute("SELECT local_seq FROM desktop_import_rows WHERE source_type='messages' AND source_seq=?",
                         (row["message_seq"],)).fetchone()
        require(msg is not None, "缺少附件对应的消息")
        row["message_seq"] = msg[0]
    elif table == "memories":
        row["pending"] = 1
        if row["source_conversation_id"]:
            mapped(db, "conversations", row["source_conversation_id"])
    elif table in ("jobs", "skill_installations"):
        row["enabled"] = 0
    elif table == "skill_releases":
        mapped(db, "skill_installations", row["skill_id"])
    elif table == "bot_teams":
        row["coordinator_id"] = mapped(db, "bots", row["coordinator_id"])
    elif table == "team_messages":
        row.pop("seq")
        def author(uid):
            if uid is None:
                return None
            return "default" if uid == account["account"] else mapped(db, "bots", uid)
        row["author_id"] = (mapped(db, "bots", row["author_id"]) if row["role"] == "assistant"
                            else author(row["author_id"]))
        mentions = json.loads(row["mentions_json"])
        row["mentions_json"] = encode([mapped(db, "bots", bot) for bot in mentions]).decode()
        for item in json.loads(row["files_json"]):
            mapped(db, "files", item["id"])
        quotes = json.loads(row["quotes_json"])
        for quote in quotes:
            mapped(db, "team_messages", quote["id"])
            quote["author_id"] = author(quote.get("author_id"))
        row["quotes_json"] = encode(quotes).decode()
    elif table == "team_sessions":
        mapped(db, "team_messages", row["message_id"])
    elif table == "team_assignments":
        require(row["status"] not in ("queued", "running"), "存在运行中的群指派")
        mapped(db, "team_sessions", row["session_id"])
        mapped(db, "team_messages", row["response_id"])
    return row


REGISTRY = """
CREATE TABLE desktop_import(
    migration_id TEXT PRIMARY KEY,source_instance TEXT NOT NULL,account TEXT NOT NULL,
    version INTEGER NOT NULL,backup_sha256 TEXT NOT NULL,created_at TEXT DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE desktop_import_rows(
    source_type TEXT NOT NULL,source_id TEXT NOT NULL,source_version TEXT NOT NULL,
    local_id TEXT NOT NULL,source_seq INTEGER,local_seq INTEGER,
    PRIMARY KEY (source_type,source_id),UNIQUE (source_type,source_seq)
);
CREATE TABLE desktop_import_blobs(sha256 TEXT PRIMARY KEY,identity TEXT NOT NULL);
"""


def existing(db):
    if not db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='desktop_import'").fetchone():
        return None
    return db.execute("SELECT * FROM desktop_import").fetchone()


def file_identity(path):
    info = regular(path).stat()
    return f"{info.st_dev}:{info.st_ino}"


def populate(db, package, files, staged_files, meta, before):
    db.executescript(REGISTRY)
    db.execute("BEGIN IMMEDIATE")
    db.execute("INSERT INTO desktop_import(migration_id,source_instance,account,version,backup_sha256) VALUES(?,?,?,?,?)",
               (meta["migration_id"],meta["source_instance"],meta["account"],VERSION,checksum(before)))
    for table, original in records(package, meta):
        row = localize(db, table, original, files, meta)
        columns = ",".join(row)
        placeholders = ",".join("?" for _ in row)
        if table == "files":
            copy_blob(original, package / "blobs", staged_files)
        handle = db.execute(f"INSERT INTO {table}({columns}) VALUES({placeholders})", tuple(row.values()))
        db.execute("INSERT INTO desktop_import_rows VALUES(?,?,?,?,?,?)",
                   (table,key(table,original),digest(original),key(table,row),original.get("seq"),
                    handle.lastrowid if "seq" in original else None))
    additions = {}
    for item in staged_files.iterdir():
        path = checked(files / item.name)
        if path.exists():
            require(checksum(path) == item.name, f"原有附件摘要不符 {item.name}")
        else:
            additions[item.name] = file_identity(item)
    db.executemany("INSERT INTO desktop_import_blobs VALUES(?,?)", additions.items())
    db.commit()
    return additions


def verify(db, package, files, meta, staged_files=None):
    info = existing(db)
    require(info and info["migration_id"] == meta["migration_id"], "此账号未启用当前清单")
    validate_db(db)
    for table, original in records(package, meta):
        row = localize(db, table, original, files, meta)
        columns = KEYS.get(table, ("id",))
        predicate = " AND ".join(f"{k}=?" for k in columns)
        stored = db.execute(f"SELECT {','.join(row)} FROM {table} WHERE {predicate}",
                            tuple(row[k] for k in columns)).fetchone()
        require(stored and dict(stored) == row, f"记录读回不符 {table}")
        mapping = db.execute("SELECT local_id,source_version FROM desktop_import_rows WHERE source_type=? AND source_id=?",
                             (table, key(table,original))).fetchone()
        require(mapping and tuple(mapping) == (key(table,row), digest(original)), f"迁移映射不符 {table}")
        if table == "files":
            copy_blob(original, staged_files or files)
    require(db.execute("SELECT count(*) FROM desktop_import_rows").fetchone()[0] == sum(meta["counts"].values()),
            "导入总数不符")


@contextlib.contextmanager
def locked(root):
    lock = checked(root / "host.lock")
    if lock.exists():
        regular(lock)
    with os.fdopen(os.open(lock,os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW,0o600), "wb") as stream:
        try:
            fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as e:
            raise MigrationError("请先关闭此账号的桌面工作区") from e
        yield


def copy_db(source, destination):
    with database(source) as src, contextlib.closing(sqlite3.connect(destination)) as out:
        src.backup(out, pages=256)
        out.execute("PRAGMA journal_mode=DELETE")
        validate_db(out)
    os.chmod(destination, 0o600)
    with reader(destination) as f:
        os.fsync(f.fileno())


@contextlib.contextmanager
def scratch(parent):
    with tempfile.TemporaryDirectory(dir=parent, prefix=".desktop-import-") as directory_name:
        yield Path(directory_name) / "agent.db"


def activate(candidate, live):
    with database(live, writable=True) as db:
        require(db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] == 0, "目标库仍在写入")
    for suffix in ("-wal", "-shm", "-journal"):
        require(not Path(str(live) + suffix).exists(), "目标数据库仍在使用，请关闭桌面工作区")
    with reader(candidate) as f:
        os.fsync(f.fileno())
    os.replace(candidate, live)
    sync_dir(live.parent)


def account_root(app_data, account):
    token = digest([account["source_instance"], account["account"]])
    root = checked(Path(app_data) / "accounts" / token)
    regular(root / "db" / "agent.db")
    return root


def finish_files(root):
    journal = checked(root / ".desktop-import.json")
    if not journal.exists():
        return
    with reader(journal) as stream:
        intent = json.load(stream)
    mid, folder = intent["migration_id"], intent["folder"]
    require(re.fullmatch(r"[a-f0-9]{64}",mid) and re.fullmatch(r"(after|failed)-[a-f0-9]{32}\.files",folder),
            "请核对本机导入日志")
    with database(root / "db" / "agent.db") as db:
        info = existing(db)
        require(not info or info["migration_id"] == mid, "请核对本机导入状态")
    if not info:
        files = root / "files" / "default"
        quarantine = directory(root / "migration-backups" / mid / folder)
        for sha, identity in intent["additions"].items():
            require(re.fullmatch(r"[0-9a-f]{64}",sha), "附件日志格式有误")
            path = checked(files / sha)
            if path.exists() and file_identity(path) == identity and checksum(path) == sha:
                target = checked(quarantine / sha)
                require(not target.exists(), "隔离目录已有同名附件")
                os.rename(path,target)
        sync_dir(quarantine)
        if files.exists():
            sync_dir(files)
    journal.unlink()
    sync_dir(root)


def switch(root, staged, additions, mid, after=None):
    files = root / "files" / "default"
    folder = after.with_suffix(".files").name if after else f"failed-{uuid.uuid4().hex}.files"
    if additions:
        with atomic_file(root / ".desktop-import.json") as out:
            out.write(encode(dict(migration_id=mid,folder=folder,additions=additions)))
    try:
        if not after and additions:
            directory(files)
            for sha in additions:
                target = checked(files / sha)
                require(not target.exists(), "发布前发现同名附件，请重新核对")
                os.rename(staged.parent / "files" / sha,target)
            sync_dir(files)
        activate(staged,root / "db" / "agent.db")
    finally:
        finish_files(root)


def migrate(operation, package, account, app_data, migration_id):
    package = checked(package)
    meta = manifest(package, account, migration_id)
    root = account_root(app_data, account)
    live = root / "db" / "agent.db"
    archive = root / "migration-backups" / meta["migration_id"]
    files = root / "files" / "default"
    before = archive / "before.db"
    result = {"migration_id": meta["migration_id"], "counts":meta["counts"], "historical_usage":meta["historical_usage"],
              "interrupted_turns":meta.get("interrupted_turns",0)}
    with locked(root):
        finish_files(root)
        with database(live) as db:
            require(db.execute("SELECT count(*) FROM users WHERE id='default'").fetchone()[0] == 1
                    and db.execute("SELECT count(*) FROM users").fetchone()[0] == 1, "请选择已初始化的单账号桌面目录")
            info = existing(db)
            if operation == "verify":
                verify(db, package, files, meta)
                return dict(result, status="verified")
            if operation == "import" and info:
                require(info["migration_id"] == meta["migration_id"], "此账号已导入其他清单，请先核对备份")
                return dict(result, status="already_imported")
            if operation == "rollback":
                require(info and info["migration_id"] == meta["migration_id"], "当前数据库不属于此迁移")
                require(info["backup_sha256"] == checksum(before), "切换前备份摘要不符")
                additions = dict(db.execute("SELECT sha256,identity FROM desktop_import_blobs"))
            blockers = scan(db, dict(account,account="default"))["blockers"]
            require(not any(blockers.values()), f"目标工作区存在待处理任务 {blockers}")
        required = 2 * live.stat().st_size
        if operation == "import":
            required += 3 * regular(package / "rows.jsonl").stat().st_size + meta["blob_bytes"]
        require(shutil.disk_usage(root).free >= required, f"可用空间不足，预计至少需要 {required} 字节")
        directory(archive)
        with scratch(live.parent) as staged:
            if operation == "rollback":
                after = archive / f"after-{uuid.uuid4().hex}.db"
                copy_db(live, after)
                sync_dir(archive)
                copy_db(before, staged)
                with database(staged,writable=True) as db:
                    paused = db.execute("UPDATE jobs SET enabled=0,next_run_at=NULL,retry_count=0 WHERE enabled=1").rowcount
                    db.commit()
                    validate_db(db)
                switch(root,staged,additions,meta["migration_id"],after)
                return dict(result, status="rolled_back", paused_jobs=paused, preserved=str(after),
                            preserved_sha256=checksum(after),preserved_files=str(after.with_suffix(".files")) if additions else None)
            with scratch(archive) as tmp:
                copy_db(live, tmp)
                os.replace(tmp, before)
                sync_dir(archive)
            copy_db(before, staged)
            staged_files = directory(staged.parent / "files")
            with database(staged,writable=True) as db:
                additions = populate(db, package, files, staged_files, meta, before)
            with database(staged) as db:
                verify(db, package, files, meta, staged_files)
            switch(root,staged,additions,meta["migration_id"])
            return dict(result, status="imported", backup=str(before),added_files=len(additions))


def main():
    parser = argparse.ArgumentParser(description="按账号迁移 open flow bot 离线快照与附件")
    commands = parser.add_subparsers(dest="operation", required=True)
    for name in ("preflight","export","import","verify","rollback"):
        sub = commands.add_parser(name)
        sub.add_argument("--server",required=True)
        sub.add_argument("--user-id",required=True)
        if name in ("preflight","export"):
            sub.add_argument("--source-db",required=True,type=Path)
            if name == "export":
                sub.add_argument("--files-root",required=True,type=Path)
        else:
            sub.add_argument("--app-data",required=True,type=Path)
            sub.add_argument("--migration-id",required=True)
        if name != "preflight":
            sub.add_argument("--package",required=True,type=Path)
    args = parser.parse_args()
    account = identity(args.server,args.user_id)
    if args.operation in ("preflight","export"):
        result = export(args.source_db,getattr(args,"files_root",None),account,getattr(args,"package",None))
    else:
        result = migrate(args.operation,args.package,account,args.app_data,args.migration_id)
    print(json.dumps(result,ensure_ascii=False,indent=2))


if __name__ == "__main__":
    os.umask(0o077)
    try:
        main()
    except (MigrationError, sqlite3.Error, OSError, ValueError, KeyError, TypeError) as error:
        sys.exit(f"迁移未完成，{error}")
