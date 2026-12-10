#!/usr/bin/env python3
"""Run stdlib reference tests; real subprocess crash, independent target DB.
No Windows calls, no app runtime, no business data, no network. All temp files.
"""
import concurrent.futures,json,os,pathlib,sqlite3,subprocess,sys,tempfile,unittest
from queue_model import Store,Rejected,digest
from target_fixture import Target

if len(sys.argv)>1 and sys.argv[1]=='child':
    _,_,db,tdb,phase=sys.argv
    s=Store(db);t=Target(tdb);r=s.claim('q','child',0);assert r
    if phase=='before_intent':os._exit(57)
    s.intent(r['id'],'child',r['generation'],1)
    if phase=='after_intent':os._exit(57)
    t.save(r['business_key'],json.loads(r['payload']))
    if phase=='after_save':os._exit(57)
    verdict,ref=t.verify(r['business_key'],r['payload_hash']);assert verdict=='applied'
    s.complete_verified(r['id'],'child',r['generation'],2,ref)
    os._exit(57)

class Test(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.db=str(pathlib.Path(self.tmp.name)/'runner.sqlite');self.tdb=str(pathlib.Path(self.tmp.name)/'target.sqlite');self.s=Store(self.db);self.s.queue('q');self.t=Target(self.tdb)
    def tearDown(self):self.t.close();self.s.close();self.tmp.cleanup()
    def add(self,k='00123',**kw):return self.s.enqueue('q',k,{'id':k,'month':'01/2026','amount':'1250.50'},**kw)
    def crash(self,phase):
        p=subprocess.run([sys.executable,__file__,'child',self.db,self.tdb,phase],check=False);self.assertEqual(p.returncode,57)
    def recover(self,id,now=1000):
        r=self.s.get(id);self.s.recover(id,r['owner'],r['generation'],worker_stopped=True,now=now)
    def check_applied(self,id,now):
        r=self.s.get(id);v,e=self.t.verify(r['business_key'],r['payload_hash']);self.assertEqual(v,'applied');self.s.reconcile(id,v,e,quiescent=True,now=now)
    def finish(self,r,now=1):
        self.s.intent(r['id'],r['owner'],r['generation'],now);self.t.save(r['business_key'],json.loads(r['payload']));v,e=self.t.verify(r['business_key'],r['payload_hash']);self.assertEqual(v,'applied');self.s.complete_verified(r['id'],r['owner'],r['generation'],now,e)
    def test_duplicate_intent(self):
        id=self.add();self.assertEqual(id,self.add())
        with self.assertRaises(Rejected):self.s.enqueue('q','00123',{'amount':'999'})
    def test_priority_delay_and_expiry(self):
        low=self.add('low');high=self.add('high',priority=10);future=self.add('future',priority=100,available=100);expired=self.add('expired',expires=1)
        r=self.s.claim('q','w',1);self.assertEqual(r['id'],high);self.finish(r,2);self.assertEqual(self.s.claim('q','w',3)['id'],low);self.assertEqual(self.s.get(expired)['status'],'expired');self.assertEqual(self.s.get(future)['status'],'pending')
    def test_concurrent_claim(self):
        for i in range(40):self.add(str(i))
        def f(k):
            store=Store(self.db)
            try:return [r['id'] for _ in range(15) if (r:=store.claim('q',str(k),0))]
            finally:store.close()
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:ids=sum(pool.map(f,range(4)),[])
        self.assertEqual(len(ids),40);self.assertEqual(len(set(ids)),40)
    def test_crash_before_intent(self):
        id=self.add();self.crash('before_intent');self.recover(id);self.assertEqual(self.s.get(id)['status'],'retry_wait');self.finish(self.s.claim('q','new',1001),1002);self.assertEqual(self.s.get(id)['status'],'succeeded')
    def test_crash_after_intent_before_effect(self):
        id=self.add();self.crash('after_intent');self.recover(id);self.assertEqual(self.s.get(id)['status'],'needs_reconciliation');self.assertIsNone(self.s.claim('q','new',1001));r=self.s.get(id);v,e=self.t.verify(r['business_key'],r['payload_hash']);self.assertEqual(v,'not_applied')
        with self.assertRaises(Rejected):self.s.reconcile(id,v,e,quiescent=False,now=1001)
        self.s.reconcile(id,v,e,quiescent=True,now=1001);self.finish(self.s.claim('q','new',1002),1003)
    def test_crash_after_external_commit(self):
        id=self.add();self.crash('after_save');self.recover(id);self.assertEqual(self.s.get(id)['status'],'needs_reconciliation');self.assertIsNone(self.s.claim('q','new',1001))
        with self.assertRaises(Rejected):self.s.cancel(id)
        self.check_applied(id,1002);self.assertEqual(self.t.db.execute('SELECT count(*) FROM records').fetchone()[0],1);self.assertEqual(self.s.get(id)['status'],'succeeded')
    def test_crash_after_terminal_commit(self):
        id=self.add();self.crash('after_terminal');self.assertEqual(self.s.get(id)['status'],'succeeded');self.assertIsNone(self.s.claim('q','new',1001))
    def test_stale_worker(self):
        id=self.add();r=self.s.claim('q','old',0);g=r['generation']
        with self.assertRaises(Rejected):self.s.recover(id,'old',g,worker_stopped=False,now=1001)
        with self.assertRaises(Rejected):self.s.intent(id,'old',g,1001)
        self.recover(id);new=self.s.claim('q','new',1001);self.assertGreater(new['generation'],g)
        with self.assertRaises(Rejected):self.s.intent(id,'old',g,1002)
        self.finish(new,1002)
    def test_unknown_is_not_transient_retry(self):
        id=self.add();r=self.s.claim('q','w',0);self.s.intent(id,'w',r['generation'],1);self.s.fail(id,'w',r['generation'],2,'NETWORK_TIMEOUT',retryable=True);self.assertEqual(self.s.get(id)['status'],'needs_reconciliation')
    def test_business_and_retry_budget(self):
        id=self.add('bad');r=self.s.claim('q','w',0);self.s.fail(id,'w',r['generation'],1,'BUSINESS_INVALID',retryable=True);self.assertEqual(self.s.get(id)['status'],'business_failed');id2=self.add('transient',max_attempts=2);r=self.s.claim('q','w',2);self.s.fail(id2,'w',r['generation'],3,'NETWORK_TIMEOUT',True,10);self.assertIsNone(self.s.claim('q','w',12));r=self.s.claim('q','w',13);self.s.fail(id2,'w',r['generation'],14,'NETWORK_TIMEOUT',True);self.assertEqual(self.s.get(id2)['status'],'system_failed')
    def test_wrong_payload_and_duplicate_unresolved(self):
        id=self.add();self.crash('after_save');self.recover(id);r=self.s.get(id);self.t.save(r['business_key'],{'wrong':True});v,e=self.t.verify(r['business_key'],r['payload_hash']);self.assertEqual(v,'unknown');self.assertIsNone(e)
        with self.assertRaises(Rejected):self.s.reconcile(id,v,e,quiescent=True,now=1001)
        self.assertEqual(self.s.get(id)['status'],'needs_reconciliation')
    def test_journal_fail_closed(self):
        id=self.add();r=self.s.claim('q','w',0);self.s.db.execute("CREATE TRIGGER fail_intent BEFORE INSERT ON operation BEGIN SELECT RAISE(ABORT,'simulated disk write failure'); END")
        with self.assertRaises(sqlite3.DatabaseError):self.s.intent(id,'w',r['generation'],1)
        self.assertEqual(self.t.db.execute('SELECT count(*) FROM records').fetchone()[0],0);self.assertIsNone(self.s.row('SELECT id FROM operation'))
    def test_backup_not_automatic_resume(self):
        id=self.add();self.crash('after_save');self.recover(id);backup=str(pathlib.Path(self.tmp.name)/'backup.sqlite');self.s.backup(backup);b=Store(backup)
        try:self.assertEqual(b.get(id)['status'],'needs_reconciliation');self.assertIsNone(b.claim('q','restored',9999))
        finally:b.close()
    def test_restore_older_snapshot_quarantine(self):
        id=self.add();backup=str(pathlib.Path(self.tmp.name)/'older.sqlite');self.s.backup(backup)
        self.finish(self.s.claim('q','w',0));b=Store(backup)
        try:
            b.quarantine_restored();self.assertEqual(b.get(id)['status'],'pending');self.assertIsNone(b.claim('q','restore',9999));self.assertEqual(self.t.db.execute('SELECT count(*) FROM records').fetchone()[0],1)
        finally:b.close()
    def test_late_external_commit_after_negative_read(self):
        id=self.add();self.crash('after_intent');self.recover(id);r=self.s.get(id)
        v,e=self.t.verify(r['business_key'],r['payload_hash']);self.assertEqual(v,'not_applied')
        # The negative query cannot rule out an external request still in flight.
        with self.assertRaises(Rejected):self.s.reconcile(id,v,e,quiescent=False,now=1001)
        self.t.save(r['business_key'],json.loads(r['payload']))
        self.check_applied(id,1002);self.assertEqual(self.t.db.execute('SELECT count(*) FROM records').fetchone()[0],1)
    def test_renew_and_expired_grant(self):
        id=self.add();r=self.s.claim('q','w',0,lease_ms=10);g=r['generation'];self.s.renew(id,'w',g,5,lease_ms=10)
        with self.assertRaises(Rejected):self.s.renew(id,'w',g,15)
        with self.assertRaises(Rejected):self.s.intent(id,'w',g,15)
        self.assertEqual(self.s.get(id)['status'],'processing') # expiry is not worker stop
    def test_1000_items_crash_at_573(self):
        for i in range(1,1001):self.add(f'INV-{i:04d}')
        for i in range(572):self.finish(self.s.claim('q','w',0),1)
        self.crash('after_save');r=self.s.row("SELECT id FROM item WHERE status='processing'");self.recover(r['id']);self.assertEqual(self.s.counts(),{'needs_reconciliation':1,'pending':427,'succeeded':572});self.check_applied(r['id'],1001)
        while (row:=self.s.claim('q','w2',1002)):self.finish(row,1003)
        self.assertEqual(self.s.counts(),{'succeeded':1000});self.assertEqual(self.t.db.execute('SELECT count(*),count(DISTINCT business_key) FROM records').fetchone()[:],(1000,1000));self.assertNotIn('1250.50',str([tuple(x) for x in self.s.db.execute('SELECT * FROM event').fetchall()]))
if __name__=='__main__':unittest.main(verbosity=2)
