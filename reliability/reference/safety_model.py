"""Pure reference safety model, not native input. All dispatch is a synthetic callback.
Do not execute actual OS operations with this class. It tests ordering and bounds only.
"""
import threading
class Unsafe(Exception):pass
class Gate:
    def __init__(self):self._lock=threading.Lock();self.epoch=1;self.latched=False;self.grant=None;self.events=[]
    def arm(self,owner,*,quiescent,healthy):
        with self._lock:
            if not quiescent or not healthy or self.grant:raise Unsafe('not safe to arm')
            self.epoch+=1;self.latched=False;self.grant=(owner,self.epoch);return self.grant
    def dispatch(self,grant,*,target_valid,steps):
        with self._lock:
            if self.latched or grant!=self.grant or not target_valid or not 0<len(steps)<=8:raise Unsafe('no dispatch grant')
            self.events.append(('dispatch',grant,tuple(steps)))
    def stop(self):
        with self._lock:self.latched=True;self.epoch+=1;self.grant=None;self.events.append(('stop',self.epoch))

def wait_for(probe,*,deadline,clock,advance,condition='visible',stable_ms=0,interval_ms=50,cancel=lambda:False):
    """One monotonic deadline; fake clock in tests; strict accessible scope.
    Real adapter must bound blocking probes separately, not sleep hardcoded."""
    stable_since=None
    if interval_ms<=0 or stable_ms<0:raise ValueError('bad wait')
    while clock()<deadline:
        if cancel():return 'cancelled'
        v=probe();now=clock()
        if cancel():return 'cancelled'
        if now>=deadline:return 'timeout'
        if v.get('unsupported'):return 'unsupported'
        if not v.get('accessible'):return 'inaccessible'
        if v.get('count',0)>1:return 'ambiguous'
        if condition=='absent':ok=v.get('count')==0
        else:ok=v.get('count')==1 and v.get(condition,False)
        if ok:
            if stable_since is None:stable_since=now
            if now-stable_since>=stable_ms:return 'ready'
        else:stable_since=None
        advance(min(interval_ms,deadline-now))
    return 'timeout'
