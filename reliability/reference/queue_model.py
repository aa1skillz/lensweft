"""Executable specification, deliberately small: one external effect per item.
NOT the product, not a sandbox. Synthetic payloads only. SQLite DELETE+FULL here
because the host Python may link an older SQLite. Production WAL must be patched.
Caller must prove previous worker stopped before recover; lease expiry is not proof.
"""
import contextlib, hashlib, json, sqlite3, pathlib, uuid

def canonical(x):
    return json.dumps(x,sort_keys=True,separators=(',',':'),ensure_ascii=False,allow_nan=False)
def digest(x): return hashlib.sha256(canonical(x).encode()).hexdigest()
class Rejected(Exception): pass
class Store:
    def __init__(self,path):
        self.db=sqlite3.connect(path, isolation_level=None,timeout=5)
        self.db.row_factory=sqlite3.Row
        self.db.execute('PRAGMA foreign_keys=ON')
        self.db.execute('PRAGMA journal_mode=DELETE')
        self.db.execute('PRAGMA synchronous=FULL')
        self.db.executescript(pathlib.Path(__file__).with_name('schema.sql').read_text())
    def close(self): self.db.close()
    @contextlib.contextmanager
    def tx(self):
        self.db.execute('BEGIN IMMEDIATE')
        try:
            yield
            self.db.execute('COMMIT')
        except BaseException:
            if self.db.in_transaction: self.db.execute('ROLLBACK')
            raise
    def row(self,sql,args=()):return self.db.execute(sql,args).fetchone()
    def get(self,id):
        r=self.row('SELECT * FROM item WHERE id=?',(id,))
        if r is None: raise Rejected('ITEM_NOT_FOUND')
        return dict(r)
    def ev(self,id,typ,g,code=None,op=None):
        # No raw payload, secret, stdout or screenshot in journal.
        self.db.execute('INSERT INTO event(item_id,type,generation,code,operation_id) VALUES(?,?,?,?,?)',(id,typ,g,code,op))
    def queue(self,q,revision='fixture-revision-1',profile='fixture-profile-1'):
        with self.tx():
            self.db.execute('INSERT INTO queue VALUES(?,?,?,0)',(q,revision,profile))
    def enqueue(self,q,key,payload,priority=0,available=0,expires=None,max_attempts=3):
        if not isinstance(key,str) or not key or len(key)>256:raise Rejected('KEY_REQUIRED')
        raw=canonical(payload)
        if len(raw.encode())>65536:raise Rejected('PAYLOAD_TOO_LARGE')
        with self.tx():
            queue=self.row('SELECT * FROM queue WHERE id=?',(q,))
            if queue is None:raise Rejected('QUEUE_NOT_FOUND')
            old=self.row('SELECT * FROM item WHERE queue_id=? AND business_key=?',(q,key))
            if old:
                if old['payload_hash']!=digest(payload) or old['revision']!=queue['revision'] or old['profile_hash']!=queue['profile_hash']:
                    raise Rejected('DUPLICATE_KEY_DIFFERENT_INTENT')
                return old['id']
            id=uuid.uuid4().hex
            seq=self.row('SELECT coalesce(max(seq),0)+1 AS n FROM item')['n']
            self.db.execute('''INSERT INTO item(id,queue_id,business_key,payload,payload_hash,revision,profile_hash,status,priority,available_at,expires_at,seq,max_attempts) VALUES(?,?,?,?,?,?,?,'pending',?,?,?,?,?)''',
                (id,q,key,raw,digest(payload),queue['revision'],queue['profile_hash'],priority,available,expires,seq,max_attempts))
            self.ev(id,'enqueued',0)
            return id
    def claim(self,q,owner,now,lease_ms=1000):
        if not owner or lease_ms<=0:raise Rejected('BAD_LEASE')
        with self.tx():
            if not self.row('SELECT id FROM queue WHERE id=? AND paused=0',(q,)):return None
            # Pending expiry only; uncertainty cannot be expired away.
            expired=self.db.execute("SELECT id,generation FROM item WHERE queue_id=? AND status IN ('pending','retry_wait') AND expires_at IS NOT NULL AND expires_at<=?",(q,now)).fetchall()
            for r in expired:self._end(dict(self.row('SELECT * FROM item WHERE id=?',(r['id'],))),'expired','EXPIRED')
            r=self.row("SELECT * FROM item WHERE queue_id=? AND status IN ('pending','retry_wait') AND available_at<=? AND attempts<max_attempts ORDER BY priority DESC,available_at,seq LIMIT 1",(q,now))
            if not r:return None
            self.db.execute("UPDATE item SET status='processing',owner=?,lease_until=?,generation=generation+1,attempts=attempts+1,error_code=NULL WHERE id=?",(owner,now+lease_ms,r['id']))
            new=self.get(r['id']);self.ev(new['id'],'claimed',new['generation']);return new
    def active(self,id,owner,g,now):
        r=self.get(id)
        if r['status']!='processing' or r['owner']!=owner or r['generation']!=g or now>=r['lease_until']:raise Rejected('STALE_OR_EXPIRED_LEASE')
        return r
    def renew(self,id,owner,g,now,lease_ms=1000):
        if lease_ms<=0:raise Rejected('BAD_LEASE')
        with self.tx():
            self.active(id,owner,g,now)
            self.db.execute('UPDATE item SET lease_until=? WHERE id=?',(now+lease_ms,id))
    def intent(self,id,owner,g,now):
        with self.tx():
            r=self.active(id,owner,g,now)
            op=self.row('SELECT * FROM operation WHERE item_id=?',(id,))
            if op and op['state']!='verified_not_applied':raise Rejected('UNRESOLVED_OR_ALREADY_APPLIED')
            opid='op-'+id # stable across attempts, distinct from attempt generation
            if op:
                self.db.execute("UPDATE operation SET state='intent',generation=?,evidence_ref=NULL WHERE id=?",(g,opid))
            else:self.db.execute("INSERT INTO operation VALUES(?,?,?,'intent',?,NULL)",(opid,id,r['payload_hash'],g))
            self.ev(id,'intent_committed',g,op=opid)
        return opid # caller may dispatch only after commit; this is not exactly-once.
    def _end(self,r,status,code=None,ref=None,available=None):
        self.db.execute('UPDATE item SET status=?,owner=NULL,lease_until=NULL,error_code=?,result_ref=?,available_at=coalesce(?,available_at) WHERE id=?',(status,code,ref,available,r['id']))
        self.ev(r['id'],status,r['generation'],code)
    def complete_verified(self,id,owner,g,now,evidence_ref):
        # Evidence supplied by trusted verifier; not merely arbitrary workflow code.
        if not evidence_ref:raise Rejected('EVIDENCE_REQUIRED')
        with self.tx():
            r=self.active(id,owner,g,now)
            op=self.row("SELECT * FROM operation WHERE item_id=? AND state='intent' AND generation=?",(id,g))
            if not op:raise Rejected('NO_ACTIVE_INTENT')
            self.db.execute("UPDATE operation SET state='verified_applied',evidence_ref=? WHERE id=?",(evidence_ref,op['id']))
            self.ev(id,'effect_verified',g,op=op['id']);self._end(r,'succeeded',ref=evidence_ref)
    def fail(self,id,owner,g,now,code,retryable=False,delay_ms=100):
        with self.tx():
            r=self.active(id,owner,g,now)
            op=self.row('SELECT * FROM operation WHERE item_id=?',(id,))
            # A transient transport error is not evidence of no external effect.
            if op and op['state'] in ('intent','uncertain'):
                self.db.execute("UPDATE operation SET state='uncertain' WHERE id=?",(op['id'],));self._end(r,'needs_reconciliation','EFFECT_UNKNOWN');return
            if code=='BUSINESS_INVALID':self._end(r,'business_failed',code)
            elif retryable and r['attempts']<r['max_attempts']:
                self._end(r,'retry_wait',code,available=now+max(1,delay_ms))
            else:self._end(r,'system_failed',code)
    def recover(self,id,owner,g,*,worker_stopped,now):
        if worker_stopped is not True:raise Rejected('QUIESCENCE_NOT_PROVEN')
        with self.tx():
            r=self.get(id)
            if r['status']!='processing' or r['generation']!=g or r['owner']!=owner:raise Rejected('STALE_RECOVERY')
            op=self.row('SELECT * FROM operation WHERE item_id=?',(id,))
            if op and op['state'] in ('intent','uncertain'):
                self.db.execute("UPDATE operation SET state='uncertain' WHERE id=?",(op['id'],));self._end(r,'needs_reconciliation','WORKER_LOST_AFTER_INTENT')
            elif r['attempts']<r['max_attempts']:self._end(r,'retry_wait','WORKER_LOST_BEFORE_INTENT',available=now+1)
            else:self._end(r,'system_failed','ATTEMPT_LIMIT')
    def reconcile(self,id,verdict,evidence_ref,*,quiescent,now):
        # Only verified external evidence; a snapshot 'not found' alone is insufficient
        # when an external request can commit late. Model target is synchronous local DB.
        if not evidence_ref or quiescent is not True:raise Rejected('RECONCILIATION_EVIDENCE_REQUIRED')
        with self.tx():
            r=self.get(id);op=self.row('SELECT * FROM operation WHERE item_id=?',(id,))
            if r['status']!='needs_reconciliation' or not op or op['state']!='uncertain':raise Rejected('NOT_RECONCILABLE')
            if verdict=='applied':
                self.db.execute("UPDATE operation SET state='verified_applied',evidence_ref=? WHERE id=?",(evidence_ref,op['id']));self._end(r,'succeeded',ref=evidence_ref)
            elif verdict=='not_applied':
                self.db.execute("UPDATE operation SET state='verified_not_applied',evidence_ref=? WHERE id=?",(evidence_ref,op['id']));self._end(r,'retry_wait' if r['attempts']<r['max_attempts'] else 'system_failed','PROVEN_NOT_APPLIED',ref=evidence_ref,available=now+1)
            else:raise Rejected('UNCERTAIN_MUST_REMAIN_UNCERTAIN')
    def cancel(self,id):
        with self.tx():
            r=self.get(id)
            if r['status'] not in ('pending','retry_wait','on_hold'):raise Rejected('STOP_OR_RECONCILE_FIRST')
            self._end(r,'cancelled','USER_CANCELLED')
    def quarantine_restored(self):
        # Must be called in exclusive restore/preflight before any worker can connect.
        # No generic unquarantine: production needs external reconciliation of snapshot age.
        with self.tx():
            self.db.execute('UPDATE queue SET paused=1')
    def counts(self):return dict(self.db.execute('SELECT status,count(*) FROM item GROUP BY status'))
    def backup(self,path):
        with sqlite3.connect(path) as dest:self.db.backup(dest)
