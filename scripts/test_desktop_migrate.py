import contextlib
import hashlib
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import desktop_migrate as tool


def connect(db):
    return contextlib.closing(sqlite3.connect(db))


def initialize(db):
    db.parent.mkdir(parents=True)
    with connect(db) as conn:
        migrations = Path(__file__).resolve().parents[1] / "backend-rs" / "migrations"
        for migration in sorted(migrations.glob("*.sql")):
            conn.executescript(migration.read_text())
        conn.commit()


def one(db, sql):
    with connect(db) as conn:
        return conn.execute(sql).fetchone()[0]


class DesktopMigration(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.base = Path(directory.name).resolve()
        self.source = self.base / "legacy/db/agent.db"
        self.files = self.base / "legacy/files"
        self.app = self.base / "desktop"
        self.pkg = self.base / "export"
        self.account = tool.identity("https://wency.example","alice")
        token = hashlib.sha256(b'["https://wency.example","alice"]').hexdigest()
        self.root = self.app / "accounts" / token
        self.live = self.root / "db/agent.db"
        initialize(self.source)
        initialize(self.live)
        with connect(self.live) as db:
            db.executescript("""
                PRAGMA journal_mode=WAL;
                INSERT INTO devices(id,user_id,name,platform,token_hash,created_at)
                    VALUES('local','default','desktop','macos','keep-local-token','t');
                INSERT INTO conversations(id,title,created_at,updated_at) VALUES('present','local','x','x');
                INSERT INTO messages(id,conversation_id,role,content,created_at) VALUES('existing','present','user','original','x');
            """)
        self.content = b"test-file"
        self.sha = hashlib.sha256(self.content).hexdigest()
        self.blob = self.files / "alice" / self.sha
        self.blob.parent.mkdir(parents=True)
        self.blob.write_bytes(self.content)
        with connect(self.source) as db:
            db.executescript("""
                INSERT INTO users(id,name,created_at,password_hash) VALUES('alice','Alice','t','credential-hash'),('bob','Bob','t','other-password');
                INSERT INTO devices(id,user_id,name,platform,token_hash,created_at)
                    VALUES('src','alice','phone','ios','credential-token','t');
                INSERT INTO bots(id,user_id,name,created_at,updated_at,settings_json)
                    VALUES('a','alice','Assistant','t','t','{"api_key":"credential-key"}'),
                          ('b','bob','Other','t','t','{}');
                INSERT INTO conversations(id,user_id,bot_id,title,created_at,updated_at)
                    VALUES('c','alice','a','Example','x','x'),('other','bob','b','Bob title','x','x');
                INSERT INTO turns(id,user_id,bot_id,conversation_id,status,created_at,input_tokens,output_tokens,cost_usd)
                    VALUES('turn','alice','a','c','completed','x',10,20,0.002);
                INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at,tool_calls_json)
                    VALUES('q','c','turn','user','Question','t',NULL),
                          ('tool','c','turn','tool','credential-result','t',NULL),
                          ('r','c','turn','assistant','Answer','t','credential-tool-call'),
                          ('other','other',NULL,'assistant','Bob content','x',NULL);
                INSERT INTO memories(id,user_id,bot_id,content,source_conversation_id,created_at,updated_at)
                    VALUES('pref','alice','a','Keep it short','c','t','t');
                INSERT INTO skill_installations(id,user_id,bot_id,enabled,changed_at) VALUES('skill','alice','a',1,'t');
                INSERT INTO skill_releases(skill_id,version,document) VALUES('skill',1,'{"title":"local"}');
                INSERT INTO jobs(id,user_id,bot_id,name,schedule,kind,timezone,prompt,enabled,created_at,updated_at,command)
                    VALUES('plan','alice','a','Daily','every','cron','UTC','read',1,'t','t',NULL),
                          ('shell','alice','a','Shell','never','once','UTC','skip',0,'t','t','credential-command');
                INSERT INTO bot_teams(id,user_id,name,coordinator_id,created_at,updated_at)
                    VALUES('personal','alice','Mine','a','t','t'),('group','alice','Multiplayer','a','t','t');
                INSERT INTO team_people(id,team_id,user_id,name,role,status,created_at)
                    VALUES('person','group','bob','Bob','executor','removed','t');
                INSERT INTO team_members(team_id,bot_id,display_name,enabled,allow_files,joined_at)
                    VALUES('personal','a','Assistant',1,0,'t');
                INSERT INTO team_messages(id,team_id,role,author_id,content,created_at)
                    VALUES('original','personal','user','alice','private','t'),
                          ('shared','group','user','bob','other-shared','t');
            """)
            db.execute("INSERT INTO files(id,sha256,name,mime,size,path,user_id,created_at) VALUES('file',?,'doc.txt','text/plain',?,?,'alice','t')",
                       (self.sha,len(self.content),f"/files/alice/{self.sha}"))
            db.execute("INSERT INTO message_attachments(message_seq,file_id,position) VALUES(1,'file',1)")
            db.commit()

    def export(self):
        return tool.export(self.source,self.files,self.account,self.pkg)

    def run_tool(self, op, mid):
        return tool.migrate(op,self.pkg,self.account,self.app,mid)

    def test_round_trip_and_rollback(self):
        original = tool.checksum(self.source)
        report = tool.export(self.source,None,self.account)
        self.assertEqual(report["shared_groups"],1)
        self.assertEqual(report["excluded_messages"],1)
        self.assertEqual(report["enabled_jobs"],1)
        manifest = self.export()
        self.assertEqual(manifest,self.export())
        mid = manifest["migration_id"]
        payload = (self.pkg / "rows.jsonl").read_text()
        for text in ("credential-", "Bob", "other-shared", "/files/alice", "keep-local-token"):
            self.assertNotIn(text,payload)
        self.assertEqual(self.run_tool("import",mid)["status"],"imported")
        self.assertEqual(self.run_tool("import",mid)["status"],"already_imported")
        self.assertEqual(self.run_tool("verify",mid)["status"],"verified")
        self.assertEqual(one(self.live,"SELECT count(*) FROM messages"),3)
        self.assertEqual(one(self.live,"SELECT content FROM messages JOIN message_attachments a ON seq=a.message_seq WHERE a.file_id='file'"),"Question")
        self.assertEqual(one(self.live,"SELECT input_tokens+output_tokens FROM turns"),30)
        self.assertEqual(one(self.live,"SELECT count(*) FROM model_charges"),0)
        self.assertEqual(one(self.live,"SELECT count(*) FROM team_messages"),1)
        self.assertEqual(one(self.live,"SELECT count(*) FROM jobs WHERE enabled"),0)
        self.assertEqual(one(self.live,"SELECT pending FROM memories"),1)
        self.assertEqual(one(self.live,"SELECT enabled FROM skill_installations"),0)
        self.assertEqual(one(self.live,"SELECT token_hash FROM devices"),"keep-local-token")
        self.assertEqual(Path(one(self.live,"SELECT path FROM files")).read_bytes(),self.content)
        with connect(self.live) as db:
            db.execute("INSERT INTO messages(id,conversation_id,role,content,created_at) VALUES('after','c','user','new','t')")
            db.commit()
        result = self.run_tool("rollback",mid)
        self.assertEqual(one(result["preserved"],"SELECT content FROM messages WHERE id='after'"),"new")
        self.assertEqual((Path(result["preserved_files"]) / self.sha).read_bytes(),self.content)
        self.assertFalse((self.root / "files/default" / self.sha).exists())
        self.assertEqual(one(self.live,"SELECT count(*) FROM messages"),1)
        self.assertEqual(tool.checksum(self.source),original)
        self.assertEqual(self.run_tool("import",mid)["status"],"imported")

    def test_interrupted_activation_disk_exhaustion_and_lock(self):
        mid = self.export()["migration_id"]
        with patch.object(tool.shutil,"disk_usage") as usage:
            usage.return_value.free = 0
            with self.assertRaisesRegex(tool.MigrationError,"空间不足"):
                self.run_tool("import",mid)
        with tool.locked(self.root):
            with self.assertRaisesRegex(tool.MigrationError,"关闭"):
                self.run_tool("import",mid)
        with patch.object(tool,"activate",side_effect=InterruptedError):
            with self.assertRaises(InterruptedError):
                self.run_tool("import",mid)
        self.assertEqual(one(self.live,"SELECT count(*) FROM messages"),1)
        self.assertFalse((self.root / "files/default" / self.sha).exists())
        self.assertEqual(len(list((self.root / "migration-backups" / mid).glob(f"failed-*.files/{self.sha}"))),1)
        self.assertEqual(self.run_tool("import",mid)["status"],"imported")

    def test_invalid_last_record_never_publishes_a_staged_blob(self):
        mid = self.export()["migration_id"]
        rows = self.pkg / "rows.jsonl"
        lines = rows.read_bytes().splitlines()
        self.assertIn(b'["files",',b"\n".join(lines[:-1]))
        table, record = json.loads(lines[-1])
        record["unexpected"] = 1
        lines[-1] = tool.encode([table,record])
        rows.write_bytes(b"\n".join(lines)+b"\n")
        with self.assertRaisesRegex(tool.MigrationError,"数据字段"):
            self.run_tool("import",mid)
        self.assertFalse((self.root / "files/default" / self.sha).exists())
        self.assertEqual(one(self.live,"SELECT count(*) FROM files"),0)

    def test_rollback_preserves_preexisting_identical_blob(self):
        mid = self.export()["migration_id"]
        path = self.root / "files/default" / self.sha
        path.parent.mkdir(parents=True)
        path.write_bytes(self.content)
        previous = path.stat().st_ino
        self.assertEqual(self.run_tool("import",mid)["added_files"],0)
        self.assertIsNone(self.run_tool("rollback",mid)["preserved_files"])
        self.assertEqual(path.stat().st_ino,previous)
        self.assertEqual(path.read_bytes(),self.content)

    def test_rollback_requires_idle_and_pauses_previously_enabled_jobs(self):
        with connect(self.live) as db:
            db.execute("""INSERT INTO jobs(id,name,schedule,kind,timezone,prompt,enabled,next_run_at,created_at,updated_at)
                      VALUES('existing-plan','Local','once','cron','UTC','read',1,'2025-01-01','t','t')""")
            db.commit()
        mid = self.export()["migration_id"]
        self.run_tool("import",mid)
        with connect(self.live) as db:
            db.execute("""INSERT INTO job_runs(id,job_id,status,started_at)
                      VALUES('already-ran','existing-plan','running','2025-01-01')""")
            db.commit()
        with self.assertRaisesRegex(tool.MigrationError,"待处理任务"):
            self.run_tool("rollback",mid)
        self.assertTrue((self.root / "files/default" / self.sha).exists())
        with connect(self.live) as db:
            db.execute("UPDATE job_runs SET status='completed',finished_at='2025-01-01' WHERE id='already-ran'")
            db.execute("UPDATE jobs SET enabled=0,last_status='completed' WHERE id='existing-plan'")
            db.commit()
        result = self.run_tool("rollback",mid)
        self.assertEqual(result["paused_jobs"],1)
        self.assertEqual(one(result["preserved"],"SELECT status FROM job_runs WHERE id='already-ran'"),"completed")
        self.assertEqual(one(self.live,"SELECT enabled FROM jobs WHERE id='existing-plan'"),0)
        self.assertIsNone(one(self.live,"SELECT next_run_at FROM jobs WHERE id='existing-plan'"))

    def test_wrong_identity_symlinks_and_digest(self):
        saved = self.blob.with_name("saved")
        self.blob.rename(saved)
        self.blob.symlink_to(saved)
        with self.assertRaisesRegex(tool.MigrationError,"符号链接"):
            self.export()
        self.blob.unlink()
        saved.rename(self.blob)
        mid = self.export()["migration_id"]
        with self.assertRaisesRegex(tool.MigrationError,"账号不匹配"):
            tool.migrate("import",self.pkg,tool.identity("https://wency.example","bob"),self.app,mid)
        (self.pkg / "blobs" / self.sha).write_bytes(b"other-doc")
        with self.assertRaisesRegex(tool.MigrationError,"摘要不符"):
            self.run_tool("import",mid)
        self.assertEqual(one(self.live,"SELECT count(*) FROM messages"),1)

    def test_active_source_and_invalid_attachment_name(self):
        with connect(self.source) as db:
            db.execute("UPDATE turns SET status='waiting_approval'")
            db.commit()
        with self.assertRaisesRegex(tool.MigrationError,"未完成"):
            self.export()
        with connect(self.source) as db:
            db.execute("UPDATE turns SET status='completed'")
            db.execute("UPDATE files SET name='../outside'")
            db.commit()
        with self.assertRaisesRegex(tool.MigrationError,"附件名"):
            self.export()

    def test_interrupted_history_and_continued_chat_are_frozen(self):
        with connect(self.source) as db:
            db.executescript("""
                UPDATE turns SET status='interrupted',pending_calls_json='sensitive-checkpoint' WHERE id='turn';
                INSERT INTO turns(id,user_id,bot_id,conversation_id,status,created_at,origin,input_tokens)
                  VALUES('later','alice','a','c','completed','y','interactive',4),
                        ('background','alice','a','c','interrupted','z','job',1);
                INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at)
                  VALUES('next','c','later','user','New question','y');
            """)
        manifest = self.export()
        self.assertEqual(manifest["interrupted_turns"],2)
        self.assertEqual(manifest["historical_usage"]["input"],15)
        self.assertNotIn("sensitive-checkpoint",(self.pkg / "rows.jsonl").read_text())
        mid = manifest["migration_id"]
        self.run_tool("import",mid)
        self.assertEqual(one(self.live,"SELECT count(*) FROM turns WHERE status='interrupted' AND pending_calls_json IS NULL"),2)
        self.assertEqual(one(self.live,"SELECT group_concat(content,'|') FROM (SELECT content FROM messages WHERE conversation_id='c' ORDER BY seq)"),
                         "Question|Answer|New question")
        self.assertEqual(one(self.live,"SELECT count(*) FROM approvals"),0)
        self.assertEqual(self.run_tool("verify",mid)["status"],"verified")
        self.assertEqual(self.run_tool("rollback",mid)["status"],"rolled_back")

    def test_pending_approvals_and_queues_still_block_frozen_history(self):
        with connect(self.source) as db:
            db.executescript("""
                UPDATE turns SET status='interrupted' WHERE id='turn';
                INSERT INTO approvals(id,turn_id,tool_call_id,tool_name,action_json,status,expires_at,created_at)
                  VALUES('pending','turn','call','shell','{}','pending','x','x');
                INSERT INTO conversation_queues(conversation_id,updated_at) VALUES('c','t');
                INSERT INTO queue_items(id,conversation_id,client_msg_id,request_hash,position,text,attachments,created_at)
                  VALUES('queued','c','later','x',1,'Pending question','[]','x');
            """)
        blockers = tool.export(self.source,None,self.account)["blockers"]
        self.assertEqual(blockers["unfinished_turns"],0)
        self.assertEqual(blockers["pending_approvals"],1)
        self.assertEqual(blockers["queued_messages"],1)
        with self.assertRaisesRegex(tool.MigrationError,"未完成"):
            self.export()

    def test_existing_local_record_is_never_replaced(self):
        mid = self.export()["migration_id"]
        with connect(self.live) as db:
            db.execute("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('c','local title','x','x')")
            db.commit()
        with self.assertRaises(sqlite3.IntegrityError):
            self.run_tool("import",mid)
        self.assertEqual(one(self.live,"SELECT title FROM conversations WHERE id='c'"),"local title")
        self.assertEqual(one(self.live,"SELECT count(*) FROM bots"),1)

    def test_export_directory_and_manifest_are_bound_to_the_source(self):
        self.pkg.mkdir()
        other = self.pkg / "rows.jsonl"
        other.write_text("another project")
        with self.assertRaisesRegex(tool.MigrationError,"空的导出目录"):
            self.export()
        self.assertEqual(other.read_text(),"another project")
        self.pkg = self.base / "isolated"
        mid = self.export()["migration_id"]
        with self.assertRaisesRegex(tool.MigrationError,"其他快照或账号"):
            tool.export(self.source,self.files,tool.identity("https://wency.example","bob"),self.pkg)
        with self.assertRaisesRegex(tool.MigrationError,"迁移 ID"):
            self.run_tool("import","0"*64)
        rows = self.pkg / "rows.jsonl"
        rows.write_bytes(rows.read_bytes().replace(b"Answer",b"Altered"))
        with self.assertRaisesRegex(tool.MigrationError,"数据摘要"):
            self.run_tool("import",mid)
        self.assertEqual(one(self.live,"SELECT count(*) FROM messages"),1)
        self.assertFalse((self.root / "files/default" / self.sha).exists())


if __name__ == "__main__":
    unittest.main()
