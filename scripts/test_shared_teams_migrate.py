import contextlib
import hashlib
import json
from pathlib import Path
import shutil
import sqlite3
import tempfile
import unittest

from desktop_migrate import MigrationError, checksum
from shared_teams_migrate import convert
from test_desktop_migrate import initialize


@contextlib.contextmanager
def opened(path):
    with contextlib.closing(sqlite3.connect(path)) as db:
        db.row_factory = sqlite3.Row
        db.execute("PRAGMA foreign_keys=ON")
        with db:
            yield db


def stamp(second):
    return f"2026-01-01T00:00:{second:02}Z"


def add_message(db, mid, author, text, second, role="user", extra=None):
    data = dict(id=mid,team_id="group",author_id=author,content=text,created_at=stamp(second),role=role)
    data.update(extra or {})
    db.execute(f"INSERT INTO team_messages({','.join(data)}) VALUES({','.join('?' for _ in data)})",tuple(data.values()))


def add_request(db, mid, second, approval, status, reply=None):
    add_message(db,mid,"member","question",second,extra={"mentions_json":'["private-bot-id"]'})
    db.execute("""INSERT INTO team_sessions(id,team_id,bot_id,message_id,created_at)
        VALUES(?, 'group','private-bot-id',?,?)""", ("s"+mid,mid,stamp(second)))
    db.execute("""INSERT INTO team_assignments(id,user_id,team_id,session_id,display_name,role,approval,status,requested_by,
        approved_by,response_id,created_at,provider,model) VALUES(?,'owner','group',?,'public name','writer',?,?,
        'member',?,?,?,'secret-provider','secret-model')""",
        ("job"+mid,"s"+mid,approval,status,"owner" if approval == "approved" else None,reply,stamp(second)))


class SharedTransfer(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.src = Path(tmp.name).resolve() / "source/data.db"
        self.dst = self.src.parents[1] / "target/data.db"
        for db_path in (self.src,self.dst):
            initialize(db_path)
            with opened(db_path) as db:
                for uid in ("owner","member","reader","departed","invite"):
                    db.execute("INSERT INTO users(id,name,created_at) VALUES(?,?,?)",(uid,uid,stamp(0)))
        with opened(self.src) as db:
            db.executescript("""
                INSERT INTO bots(id,user_id,name,created_at,updated_at,system_prompt,model)
                    VALUES('private-bot-id','owner','secret-name','x','x','secret-prompt','secret-model');
                INSERT INTO conversations(id,title,created_at,updated_at,user_id,bot_id)
                    VALUES('dm','secret-chat','x','x','owner','private-bot-id');
                INSERT INTO messages(id,conversation_id,role,content,created_at)
                    VALUES('dm-msg','dm','tool','secret-tool','x');
                INSERT INTO conversation_summaries(conversation_id,through_seq,summary,created_at,updated_at)
                    VALUES('dm',1,'secret-summary','x','x');
                INSERT INTO bot_teams(id,user_id,name,coordinator_id,created_at,updated_at,chat_id,auto_approve_executors)
                    VALUES('group','owner','Friends','private-bot-id','2026-01-01T00:00:00Z','2026-01-01T00:00:50Z',NULL,1),
                          ('private','owner','Mine','private-bot-id','x','x',NULL,1),
                          ('delegation','owner','secret-delegation','private-bot-id','x','x','dm',1);
                INSERT INTO team_members(team_id,bot_id,display_name,role,enabled,allow_files,joined_at)
                    VALUES('group','private-bot-id','Public','writer',1,1,'t');
                INSERT INTO team_people(id,team_id,user_id,name,role,status,joined_at,created_at,visible_after)
                    VALUES('left','group','departed','Old','executor','removed','2026-01-01T00:00:01Z','x',0),
                          ('active','group','member','Member','executor','active','2026-01-01T00:00:02Z','x',0),
                          ('old-reader','group','reader','Reader','executor','removed','2026-01-01T00:00:01Z','x',0),
                          ('reader','group','reader','Reader','observer','active','2026-01-01T00:00:03Z','x',4),
                          ('wait','group','invite','Invite','executor','invited',NULL,'x',0);
            """)
            add_message(db,"personal","owner","secret-before-invite",1)
            add_message(db,"first","member","first visible",3)
            add_message(db,"removed-author","departed","secret-removed",4)
            entry = {"id":"tf-1","name":"published.txt","size":2}
            add_message(db,"attachment","owner","old attachment",5,extra={"files_json":json.dumps([entry])})
            data = b"hi"
            db.execute("""INSERT INTO team_files(id,team_id,message_id,uploaded_by,name,size,sha256,content)
                VALUES('tf-1','group','attachment','owner','published.txt',2,?,?)""",
                (hashlib.sha256(data).hexdigest(),data))
            db.execute("INSERT INTO team_file_links(team_id,message_id,file_id) VALUES('group','attachment','tf-1')")
            add_message(db,"post","member","plain",6,extra={"quotes_json":'[{"excerpt":"secret-quote"}]',
                        "files_json":'[{"id":"private-file","name":"secret-file"}]'})
            add_message(db,"unknown","private-bot-id","secret-unlinked",7,role="assistant")
            add_request(db,"public",9,"approved","completed")
            add_message(db,"reply","private-bot-id","final output",10,role="assistant")
            db.execute("UPDATE team_assignments SET response_id='reply' WHERE id='jobpublic'")
            add_request(db,"pending",11,"pending","queued")
            add_request(db,"no",12,"rejected","blocked")

    def preview(self):
        return convert(self.src,self.dst,"group")

    def apply(self):
        return convert(self.src,self.dst,"group",self.preview()["migration_id"])

    def test_projection_boundaries_and_retry(self):
        original = checksum(self.src)
        with opened(self.dst) as db:
            db.execute("""INSERT INTO shared_teams(id,owner,client_team_id,request_hash,name,coordinator_id,created_at,updated_at)
                VALUES('other','owner','other','x','existing','unrelated','x','x')""")
            db.execute("""INSERT INTO shared_messages(seq,id,team_id,role,author_id,display_name,content,created_at)
                VALUES(101,'earlier','other','user','owner','owner','original','x')""")
        result = self.apply()
        room = result["team_id"]
        self.assertEqual(result["status"],"imported")
        self.assertEqual(result["approvals"],{"pending":1,"approved":1,"rejected":1})
        self.assertNotIn("secret",json.dumps(result))
        with opened(self.dst) as db:
            self.assertEqual(db.execute("PRAGMA foreign_key_check").fetchall(),[])
            def visible(uid):
                return [r[0] for r in db.execute("""SELECT m.id FROM shared_messages m JOIN shared_people p
                  ON m.team_id=p.team_id WHERE p.user_id=? AND p.status='active' AND m.seq>p.visible_after ORDER BY m.seq""",(uid,))]
            self.assertEqual(visible("reader"),["post","public","reply","pending","no"])
            self.assertEqual(visible("member"),["first","attachment"]+visible("reader"))
            self.assertEqual(visible("departed"),[])
            self.assertEqual(visible("invite"),[])
            self.assertEqual(db.execute("SELECT role FROM shared_people WHERE user_id='reader'").fetchone()[0],"observer")
            self.assertEqual(db.execute("SELECT status FROM shared_people WHERE user_id='invite'").fetchone()[0],"invited")
            self.assertEqual(db.execute("SELECT content FROM shared_files").fetchone()[0],b"hi")
            self.assertEqual(db.execute("SELECT count(*) FROM shared_assignments WHERE status IN ('queued','running')").fetchone()[0],0)
            self.assertEqual(db.execute("SELECT response_id FROM shared_assignments WHERE status='completed'").fetchone()[0],"reply")
            self.assertEqual(db.execute("SELECT count(*) FROM shared_bots WHERE device_id IS NOT NULL").fetchone()[0],0)
            self.assertEqual(db.execute("SELECT auto_approve_executors FROM shared_teams WHERE id=?",(room,)).fetchone()[0],0)
            for table in ("shared_teams","shared_messages","shared_files","shared_bots","shared_assignments","shared_people"):
                payload = repr([tuple(r) for r in db.execute(f"SELECT * FROM {table}")])
                self.assertNotIn("secret-",payload)
                self.assertNotIn("private-bot-id",payload)
            db.execute("UPDATE shared_people SET status='removed' WHERE user_id='member'")
        self.assertEqual(self.apply()["status"],"already_imported")
        with opened(self.dst) as db:
            self.assertEqual(db.execute("SELECT status FROM shared_people WHERE user_id='member'").fetchone()[0],"removed")
            self.assertEqual(db.execute("SELECT count(*) FROM shared_events").fetchone()[0],1)
        self.assertEqual(checksum(self.src),original)

    def test_invalid_target_and_private_sources_fail_closed(self):
        with self.assertRaises(MigrationError):
            convert(self.src,self.src,"group")
        for tid in ("private","delegation"):
            with self.assertRaises(MigrationError):
                convert(self.src,self.dst,tid)
        with opened(self.dst) as db:
            db.execute("UPDATE users SET created_at='other-instance' WHERE id='member'")
        with self.assertRaisesRegex(MigrationError,"身份"):
            self.preview()
        with opened(self.dst) as db:
            db.execute("UPDATE users SET created_at=?,disabled_at='x' WHERE id='member'",(stamp(0),))
        with self.assertRaisesRegex(MigrationError,"停用"):
            self.preview()

    def test_no_implicit_approval_or_stale_access(self):
        receipt = self.preview()
        with opened(self.src) as db:
            db.execute("UPDATE team_assignments SET approved_by='reader' WHERE response_id='reply'")
            db.execute("UPDATE team_files SET content=NULL")
        with self.assertRaisesRegex(MigrationError,"快照"):
            convert(self.src,self.dst,"group",receipt["migration_id"])
        result = self.apply()
        self.assertEqual(result["files"],0)
        with opened(self.dst) as db:
            self.assertIsNone(db.execute("SELECT 1 FROM shared_messages WHERE id='reply'").fetchone())
            self.assertIsNone(db.execute("SELECT 1 FROM shared_assignments WHERE approval='approved'").fetchone())
        with opened(self.src) as db:
            db.execute("UPDATE team_assignments SET status='running' WHERE id='jobpending'")
        with self.assertRaisesRegex(MigrationError,"运行中"):
            self.preview()

    def test_destination_conflict_rolls_back_all_writes(self):
        with opened(self.dst) as db:
            db.executescript("""
                INSERT INTO shared_teams(id,owner,client_team_id,request_hash,name,coordinator_id,created_at,updated_at)
                    VALUES('collision','owner','other','x','existing','other','x','x');
                INSERT INTO shared_messages(id,team_id,role,author_id,display_name,content,created_at)
                    VALUES('public','collision','user','owner','owner','keep','x');
            """)
        with self.assertRaises(sqlite3.IntegrityError):
            self.apply()
        with opened(self.dst) as db:
            self.assertEqual(db.execute("SELECT count(*) FROM shared_teams").fetchone()[0],1)
            self.assertEqual(db.execute("SELECT count(*) FROM shared_bots").fetchone()[0],0)
            self.assertEqual(db.execute("SELECT content FROM shared_messages").fetchone()[0],"keep")

    def test_copied_database_membership_and_untrusted_response_link(self):
        with opened(self.src) as db:
            db.execute("UPDATE team_assignments SET response_id='post' WHERE id='jobpublic'")
        shutil.copyfile(self.src,self.dst)
        original = self.preview()
        with opened(self.dst) as db:
            db.execute("UPDATE team_people SET status='removed' WHERE id='reader'")
        with self.assertRaisesRegex(MigrationError,"旧群关系"):
            convert(self.src,self.dst,"group",original["migration_id"])
        shutil.copyfile(self.src,self.dst)
        self.apply()
        with opened(self.dst) as db:
            self.assertIsNone(db.execute("SELECT 1 FROM shared_assignments WHERE response_id IS NOT NULL").fetchone())
            self.assertIsNone(db.execute("SELECT 1 FROM shared_messages WHERE id='reply'").fetchone())


if __name__ == "__main__":
    unittest.main()
