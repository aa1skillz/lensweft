import unittest
from safety_model import Gate,Unsafe,wait_for
class Test(unittest.TestCase):
    def test_stop_epoch(self):
        gate=Gate();grant=gate.arm('old',quiescent=True,healthy=True);gate.dispatch(grant,target_valid=True,steps=['down','up']);gate.stop()
        with self.assertRaises(Unsafe):gate.dispatch(grant,target_valid=True,steps=['click'])
        with self.assertRaises(Unsafe):gate.arm('new',quiescent=False,healthy=True)
        new=gate.arm('new',quiescent=True,healthy=True)
        with self.assertRaises(Unsafe):gate.dispatch(grant,target_valid=True,steps=['click'])
        gate.dispatch(new,target_valid=True,steps=['click']);self.assertEqual([e[0] for e in gate.events],['dispatch','stop','dispatch'])
    def test_input_scope_and_batch(self):
        gate=Gate();grant=gate.arm('w',quiescent=True,healthy=True)
        with self.assertRaises(Unsafe):gate.dispatch(grant,target_valid=False,steps=['click'])
        with self.assertRaises(Unsafe):gate.dispatch(grant,target_valid=True,steps=['key']*9)
        self.assertEqual(gate.events,[])
    def fakewait(self,probe,**kw):
        t=[0]
        def advance(d):t[0]+=d
        out=wait_for(lambda:probe(t[0]),deadline=200,clock=lambda:t[0],advance=advance,**kw)
        return out,t[0]
    def test_wait_ready_and_stable(self):
        self.assertEqual(self.fakewait(lambda t:{'accessible':True,'count':1,'visible':t>=50},stable_ms=100),('ready',150))
    def test_wait_single_deadline(self):
        self.assertEqual(self.fakewait(lambda t:{'accessible':True,'count':1,'visible':False}),('timeout',200))
    def test_absence_is_not_inaccessible(self):
        self.assertEqual(self.fakewait(lambda t:{'accessible':False,'count':0},condition='absent')[0],'inaccessible')
        self.assertEqual(self.fakewait(lambda t:{'accessible':True,'count':0},condition='absent')[0],'ready')
    def test_ambiguity_and_unsupported(self):
        self.assertEqual(self.fakewait(lambda t:{'accessible':True,'count':2,'visible':True})[0],'ambiguous')
        self.assertEqual(self.fakewait(lambda t:{'unsupported':True})[0],'unsupported')
    def test_cancel(self):
        self.assertEqual(self.fakewait(lambda t:{'accessible':True,'count':1,'visible':True},cancel=lambda:True)[0],'cancelled')
if __name__=='__main__':unittest.main(verbosity=2)
