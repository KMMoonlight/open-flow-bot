import argparse
from bisect import bisect_right
from collections import Counter
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import sys
import uuid

from desktop_migrate import MigrationError, database, digest, encode, regular, require


def time_value(value):
    if not isinstance(value, str):
        return None
    try:
        stamp = datetime.fromisoformat(value.replace("Z", "+00:00"))
        return stamp if stamp.tzinfo is not None else None
    except ValueError:
        return None


def array(text):
    try:
        value = json.loads(text)
        return value if isinstance(value, list) else None
    except (TypeError, ValueError):
        return None


def account(src, dst, uid):
    query = "SELECT id,name,created_at FROM users WHERE id=? AND disabled_at IS NULL"
    original = src.execute(query, (uid,)).fetchone()
    current = dst.execute(query, (uid,)).fetchone()
    require(original and current and tuple(original) == tuple(current), "源帐号与目标帐号的身份不一致或已停用")
    return dict(original)


def roster(src, dst, team):
    owner, tid = team["user_id"], team["id"]
    members = {owner: dict(account(src, dst, owner), status="active", role="owner",
                           joined_at=team["created_at"], boundary=0)}
    query = """SELECT id,user_id,role,status,joined_at,visible_after FROM team_people
        WHERE team_id=? AND status IN ('active','invited') ORDER BY id"""
    for row in src.execute(query, (tid,)):
        uid = row["user_id"]
        require(uid and uid not in members and row["role"] in ("executor", "observer"), "旧群成员关系异常")
        active = row["status"] == "active"
        require(not active or time_value(row["joined_at"]), "缺少可靠的入群时间，请保留原库查阅")
        members[uid] = dict(account(src, dst, uid), membership=row["id"], role=row["role"], status=row["status"],
                            joined_at=row["joined_at"] if active else None, boundary=max(0, row["visible_after"]))
    require(any(p["status"] == "active" and p["role"] != "owner" for p in members.values()),
            "仅支持存在已接受邀请成员的真人群")
    return members


def published_bots(src, team):
    query = """SELECT m.bot_id,m.display_name,m.role FROM team_members m
        JOIN bots b ON b.id=m.bot_id AND b.user_id=? AND b.archived_at IS NULL
        WHERE m.team_id=? AND m.enabled=1 ORDER BY m.bot_id"""
    bots = {r["bot_id"]:dict(r) for r in src.execute(query, (team["user_id"],team["id"]))}
    require(1 <= len(bots) <= 8 and team["coordinator_id"] in bots, "请先核对群主、公开助手和协调者")
    return bots


def assignment_index(src, tid, owner, bots):
    query = """SELECT a.id,a.user_id,s.bot_id,s.message_id,a.response_id,a.status,a.approval,
        a.requested_by,a.approved_by,a.created_at,a.started_at,a.finished_at
        FROM team_assignments a JOIN team_sessions s ON s.team_id=a.team_id AND s.id=a.session_id
        WHERE a.team_id=? ORDER BY a.id"""
    requests = {}
    responses = {}
    require(not src.execute("SELECT 1 FROM team_assignments WHERE team_id=? AND status='running'", (tid,)).fetchone(),
            "存在运行中的旧指派，请停止旧服务并核对结果")
    for item in src.execute(query, (tid,)):
        row = dict(item)
        if row["user_id"] != owner or row["bot_id"] not in bots:
            continue
        if row["approved_by"] not in (owner,None):
            continue
        if row["approval"] == "approved" and row["approved_by"] != owner:
            continue
        if row["approval"] != "approved" and row["approved_by"] is not None:
            continue
        row["requested_by"] = row["requested_by"] or owner
        requests.setdefault(row["message_id"], []).append(row)
        if row["response_id"]:
            require(row["response_id"] not in responses, "旧指派的回复关联重复")
            responses[row["response_id"]] = row
    return requests, responses


def visible_boundaries(src, tid, members):
    eligible = [(p,time_value(p["joined_at"])) for p in members.values()
                if p["role"] != "owner" and p["status"] == "active"]
    for row in src.execute("SELECT seq,created_at FROM team_messages WHERE team_id=? ORDER BY seq", (tid,)):
        stamp = time_value(row["created_at"])
        if stamp:
            for person,joined in eligible:
                if stamp <= joined:
                    person["boundary"] = max(person["boundary"],row["seq"])
    return min(p["boundary"] for p,_ in eligible)


def original_files(src, tid, message):
    listed = array(message["files_json"]) or []
    if len(listed) > 4:
        return []
    query = """SELECT f.id,f.name,f.size,f.sha256,f.pinned,f.content FROM team_files f
        JOIN team_file_links link ON link.team_id=f.team_id AND link.file_id=f.id AND link.message_id=f.message_id
        WHERE f.team_id=? AND f.message_id=? AND f.uploaded_by=? AND f.id=? AND f.content IS NOT NULL"""
    files = {}
    for reference in listed:
        if not isinstance(reference, dict) or not isinstance(reference.get("id"),str):
            continue
        row = src.execute(query, (tid,message["id"],message["author_id"],reference["id"])).fetchone()
        if row is None or any(row[k] != reference.get(k) for k in ("id","name","size")):
            continue
        if not re.fullmatch(r"tf-[a-zA-Z0-9_-]{1,120}",row["id"]):
            continue
        if not re.fullmatch(r"[^./\\\x00-\x1f][^/\\\x00-\x1f]{0,194}\.(txt|md|csv|json)",row["name"],re.I):
            continue
        data = row["content"]
        if not isinstance(data,bytes) or len(data) != row["size"] or b"\0" in data:
            continue
        if hashlib.sha256(data).hexdigest() != row["sha256"]:
            continue
        try:
            data.decode()
        except UnicodeDecodeError:
            continue
        files[row["id"]] = {key:row[key] for key in ("id","name","size","sha256","pinned")}
    return list(files.values())


def source_plan(src, dst, tid):
    team = src.execute("""SELECT id,user_id,name,coordinator_id,revision,created_at,updated_at
        FROM bot_teams WHERE id=? AND chat_id IS NULL""", (tid,)).fetchone()
    require(team, "请选择旧版真人群，私聊委派不可转换")
    members = roster(src,dst,team)
    bots = published_bots(src,team)
    owner = team["user_id"]
    earliest = visible_boundaries(src,tid,members)
    requests,responses = assignment_index(src,tid,owner,bots)
    messages, assignments, clear_inputs, approved_replies = {}, {}, set(), set()
    query = """SELECT seq,id,role,author_id,content,mentions_json,files_json,quotes_json,created_at
        FROM team_messages WHERE team_id=? AND seq>? ORDER BY seq"""
    for row in src.execute(query, (tid,earliest)):
        mid, author = row["id"], row["author_id"]
        if not time_value(row["created_at"]):
            continue
        msg = {key:row[key] for key in ("seq","id","role","author_id","content","created_at")}
        msg.update(files=[],mentions=[])
        if row["role"] == "user":
            actor = members.get(author)
            if not actor or actor["status"] != "active" or actor["role"] not in ("owner","executor"):
                continue
            if row["seq"] <= actor["boundary"]:
                continue
            msg["display_name"] = actor["name"]
            msg["files"] = original_files(src,tid,row)
            if not msg["content"].strip() and not msg["files"]:
                continue
            targets = array(row["mentions_json"]) or []
            msg["mentions"] = list(dict.fromkeys(b for b in targets if isinstance(b,str) and b in bots))
            if array(row["files_json"]) == [] and array(row["quotes_json"]) == []:
                clear_inputs.add(mid)
            for job in requests.get(mid, []):
                if job["requested_by"] == author and job["bot_id"] in msg["mentions"]:
                    assignments[job["id"]] = job
        elif row["role"] == "assistant":
            job = responses.get(mid)
            if not job or job["id"] not in assignments or job["bot_id"] != author:
                continue
            if job["status"] != "completed" or job["approval"] != "approved" or job["message_id"] not in clear_inputs:
                continue
            start = messages[job["message_id"]]["seq"]
            if any(start <= p["boundary"] < row["seq"] for p in members.values() if p["status"] == "active"):
                continue
            msg["display_name"] = bots[author]["display_name"]
            approved_replies.add(mid)
        else:
            continue
        messages[mid] = msg
    for job in assignments.values():
        if job["status"] == "completed" and job["response_id"] not in approved_replies:
            job["status"] = "blocked"
        if job["status"] == "queued":
            job["status"] = "blocked"
        if job["status"] != "completed":
            job["response_id"] = None
    total = src.execute("SELECT count(*) FROM team_messages WHERE team_id=?", (tid,)).fetchone()[0]
    return dict(version=1,team=dict(team),members=members,bots=bots,messages=list(messages.values()),
                assignments=list(assignments.values()),omitted_messages=total-len(messages))


def report(plan):
    return dict(migration_id=digest(plan),members=dict(Counter(p["status"] for p in plan["members"].values())),
                bots=len(plan["bots"]),messages=len(plan["messages"]),omitted_messages=plan["omitted_messages"],
                files=sum(len(m["files"]) for m in plan["messages"]),
                approvals=dict(Counter(a["approval"] for a in plan["assignments"])))


def write_plan(src, dst, plan, summary):
    team = plan["team"]
    owner = team["user_id"]
    client = "legacy-" + digest([owner,team["id"]])
    mid = summary["migration_id"]
    existing = dst.execute("SELECT id,request_hash FROM shared_teams WHERE owner=? AND client_team_id=?",
                           (owner,client)).fetchone()
    if existing:
        require(existing["request_hash"] == mid, "此群已转换且快照已变更，请保留两端记录进行核对")
        return dict(summary,status="already_imported",team_id=existing["id"])
    room = "st-" + uuid.uuid4().hex
    bots = {bid:uuid.uuid4().hex for bid in plan["bots"]}
    people = {uid:uuid.uuid4().hex for uid in plan["members"]}
    dst.execute("""INSERT INTO shared_teams(id,owner,client_team_id,request_hash,name,coordinator_id,revision,created_at,updated_at)
        VALUES(?,?,?,?,?,?,?,?,?)""", (room,owner,client,mid,team["name"],bots[team["coordinator_id"]],
                                      team["revision"]+1,team["created_at"],team["updated_at"]))
    for old,bot in plan["bots"].items():
        dst.execute("""INSERT INTO shared_bots(team_id,bot_id,display_name,role,allow_files)
            VALUES(?,?,?,?,0)""", (room,bots[old],bot["display_name"],bot["role"]))
    origin_seq, new_seq = [], []
    for msg in plan["messages"]:
        mentions = encode([bots[bid] for bid in msg["mentions"]]).decode()
        files = encode([{k:f[k] for k in ("id","name","size")} for f in msg["files"]]).decode()
        author = msg["author_id"] if msg["role"] == "user" else bots[msg["author_id"]]
        added = dst.execute("""INSERT INTO shared_messages(id,team_id,role,author_id,display_name,content,mentions,files,created_at)
            VALUES(?,?,?,?,?,?,?,?,?)""", (msg["id"],room,msg["role"],author,msg["display_name"],msg["content"],
                                          mentions,files,msg["created_at"]))
        origin_seq.append(msg["seq"])
        new_seq.append(added.lastrowid)
    for uid,person in plan["members"].items():
        position = bisect_right(origin_seq,person["boundary"])
        boundary = new_seq[position-1] if position else 0
        dst.execute("""INSERT INTO shared_people(id,team_id,user_id,role,status,joined_at,visible_after,read_seq)
            VALUES(?,?,?,?,?,?,?,?)""", (people[uid],room,uid,person["role"],person["status"],person["joined_at"],
                                        boundary,new_seq[-1] if new_seq else 0))
    for msg in plan["messages"]:
        for file in msg["files"]:
            data = src.execute("SELECT content FROM team_files WHERE id=? AND team_id=?",
                               (file["id"],team["id"])).fetchone()[0]
            dst.execute("""INSERT INTO shared_files(id,team_id,member_id,message_id,name,sha256,content,pinned)
                VALUES(?,?,?,?,?,?,?,?)""", (file["id"],room,people[msg["author_id"]],msg["id"],file["name"],
                                            file["sha256"],data,file["pinned"]))
    for job in plan["assignments"]:
        bot = plan["bots"][job["bot_id"]]
        dst.execute("""INSERT INTO shared_assignments(id,team_id,owner,bot_id,message_id,display_name,role,status,approval,
            requested_by,approved_by,reason,response_id,created_at,started_at,finished_at)
            VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)""",
            (uuid.uuid4().hex,room,owner,bots[job["bot_id"]],job["message_id"],bot["display_name"],bot["role"],
             job["status"],job["approval"],job["requested_by"],job["approved_by"],
             None if job["status"] == "completed" else "migration",job["response_id"],job["created_at"],
             job["started_at"],job["finished_at"] or team["updated_at"]))
    dst.execute("""INSERT INTO shared_events(team_id,kind,revision,created_at)
        VALUES(?,'migration',?,?)""", (room,team["revision"]+1,team["updated_at"]))
    require(not dst.execute("""SELECT 1 FROM shared_assignments WHERE team_id=? AND
        (status IN ('running','queued') OR device_id IS NOT NULL OR request_id IS NOT NULL)""",(room,)).fetchone(),
        "旧指派未冻结")
    rows = dst.execute("SELECT id FROM shared_messages WHERE team_id=? ORDER BY seq", (room,))
    require([r[0] for r in rows] == [m["id"] for m in plan["messages"]], "群消息数量或顺序不符")
    return dict(summary,status="imported",team_id=room)


def convert(source, target, team_id, migration_id=None):
    require(not regular(source).samefile(regular(target)), "源库和目标离线副本必须不同")
    with database(source) as src, database(target,writable=migration_id is not None) as dst:
        if migration_id is not None:
            dst.execute("BEGIN IMMEDIATE")
        plan = source_plan(src,dst,team_id)
        summary = report(plan)
        if dst.execute("SELECT 1 FROM bot_teams WHERE id=?", (team_id,)).fetchone():
            require(digest(source_plan(dst,dst,team_id)) == summary["migration_id"],
                    "目标副本的旧群关系或记录已变化，请重新核对切换快照")
        if migration_id is None:
            return dict(summary,status="preview")
        require(migration_id == summary["migration_id"], "快照或账号已变化，请重新预检")
        result = write_plan(src,dst,plan,summary)
        dst.commit()
        return result


def main():
    parser = argparse.ArgumentParser(description="将一个旧真人群转换到已升级的同实例网关离线副本")
    parser.add_argument("action", choices=["preview","import"])
    parser.add_argument("--source-db",type=Path,required=True,help="旧端停写后的一致性快照，源库只读")
    parser.add_argument("--target-db",type=Path,required=True,help="另一份同实例离线副本，已升级至 shared_teams 表结构")
    parser.add_argument("--team-id",required=True,help="原真人群 ID")
    parser.add_argument("--migration-id",help="preview 输出的迁移 ID，import 时必填")
    args = parser.parse_args()
    if (args.action == "import") != bool(args.migration_id):
        parser.error("请先运行 preview，随后在 import 时指定 --migration-id")
    print(json.dumps(convert(args.source_db,args.target_db,args.team_id,args.migration_id),indent=2))


if __name__ == "__main__":
    os.umask(0o077)
    try:
        main()
    except (MigrationError,sqlite3.Error,OSError,TypeError,ValueError,KeyError) as error:
        sys.exit(f"转换未完成，{error}")
