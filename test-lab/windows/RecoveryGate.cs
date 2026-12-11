// Test-only synchronization with a single local lab run. All events are opened
// by nonce. The supervisor owns their lifetime and every wait has a hard limit.
sealed class RecoveryGate(string nonce, string faultEmployee) : IDisposable
{
    readonly EventWaitHandle ready = Open(nonce, "ready");
    readonly EventWaitHandle entered = Open(nonce, "entered");
    readonly EventWaitHandle permitWrite = Open(nonce, "permit-write");
    readonly EventWaitHandle flushed = Open(nonce, "flushed");
    readonly EventWaitHandle release = Open(nonce, "release");
    readonly EventWaitHandle acknowledged = Open(nonce, "ack");
    public EventWaitHandle ArmEnable { get; } = Open(nonce, "arm-enable");
    public EventWaitHandle ArmInject { get; } = Open(nonce, "arm-inject");
    public EventWaitHandle ArmAck { get; } = Open(nonce, "arm-ack");
    public EventWaitHandle Armed { get; } = Open(nonce, "armed");
    public EventWaitHandle Control { get; } = Open(nonce, "control");
    public EventWaitHandle ControlDone { get; } = Open(nonce, "control-done");
    public ChildTimings Timings { get; } = new(nonce);
    int saves;

    public int BeginSave() => ++saves;

    static EventWaitHandle Open(string nonce, string name) =>
        EventWaitHandle.OpenExisting($"Local\\Lensweft-{Guid.ParseExact(nonce, "N"):N}-{name}");

    public void Ready()
    {
        Timings.RecordFixtureEvent(FixtureEvent.ShownReady);
        ready.Set();
    }

    public void BeforeWrite(string employee)
    {
        if (employee != faultEmployee) return;
        entered.Set();
        if (!permitWrite.WaitOne(TimeSpan.FromSeconds(40)))
            throw new TimeoutException("Fixture write gate expired.");
    }

    public void AfterFlush(string employee)
    {
        if (employee != faultEmployee) return;
        flushed.Set();
        if (!release.WaitOne(TimeSpan.FromSeconds(40)))
            throw new TimeoutException("Fixture acknowledgement gate expired.");
    }

    public void Acknowledge() => acknowledged.Set();

    public void Dispose()
    {
        ready.Dispose();
        entered.Dispose();
        permitWrite.Dispose();
        flushed.Dispose();
        release.Dispose();
        acknowledged.Dispose();
        Control.Dispose();
        ArmEnable.Dispose();
        ArmInject.Dispose();
        ArmAck.Dispose();
        Armed.Dispose();
        ControlDone.Dispose();
        Timings.Dispose();
    }
}
