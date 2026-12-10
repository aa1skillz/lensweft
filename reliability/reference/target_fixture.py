"""Separate, deliberately non-idempotent business target. Synthetic local DB only."""
import sqlite3, json
from queue_model import digest
class Target:
    def __init__(self,path):
        self.db=sqlite3.connect(path)
        self.db.execute('PRAGMA journal_mode=DELETE');self.db.execute('PRAGMA synchronous=FULL')
        self.db.execute('CREATE TABLE IF NOT EXISTS records(seq INTEGER PRIMARY KEY,business_key TEXT NOT NULL,payload_hash TEXT NOT NULL)');self.db.commit()
    def save(self,key,payload):
        # Repeated save really creates a duplicate. The runner must not blindly replay.
        self.db.execute('INSERT INTO records(business_key,payload_hash) VALUES(?,?)',(key,digest(payload)));self.db.commit()
    def verify(self,key,expected_hash):
        rows=self.db.execute('SELECT seq,payload_hash FROM records WHERE business_key=?',(key,)).fetchall()
        if len(rows)==1 and rows[0][1]==expected_hash:return ('applied','fixture-record:'+str(rows[0][0]))
        if not rows:return ('not_applied','fixture-no-record:'+key)
        return ('unknown',None)
    def close(self):self.db.close()
