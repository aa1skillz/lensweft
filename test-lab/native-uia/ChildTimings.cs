using System.Diagnostics;
using System.IO.MemoryMappedFiles;

enum ChildPhase
{
    UiaResolve, UiaSet, UiaRead, UiaInvoke,
    FixtureBeforeWrite, FixtureScan, FixtureWrite, FixtureFlush, FixtureBeforeAck, FixtureAck,
}

// New members are appended so existing numeric values stay stable.
enum FixtureEvent { ShownReady, Activated, Deactivated, HandleCreated, HandleDestroyed }
// Closed control enum only; never an AutomationId or provider-supplied string.
enum SetValueField { EmployeeId, Amount, Receipt }
// ReturnUs is null when SetValue had not returned at collection (e.g. it threw or the worker ended).
sealed record SetValueMark(int Ordinal, SetValueField Field, long StartUs, long? ReturnUs);
// One-item arm control. ClickForeground is a raw handle: it stays in this local map and
// is classified by the supervisor; it is never serialized.
sealed record ArmRecord(long? EnabledUs, int DisabledInjections, long? ClickUs, long ClickForeground);
sealed record FixtureEventSample(FixtureEvent Event, long ElapsedUs);
sealed record FixtureLifecycle(IReadOnlyList<FixtureEventSample> Events, bool Truncated);

// One writer for the worker phases and one for the fixture phases. The supervisor
// reads after joining both. Store durations, ordinal/stage markers and fixture events.
sealed class ChildTimings : IDisposable
{
    const int MaxItems = 1000;
    static readonly int PhaseCount = Enum.GetValues<ChildPhase>().Length;
    const int Epoch = 2 * sizeof(long);
    const int EventCount = Epoch + sizeof(long);
    const int EventStart = EventCount + sizeof(long);
    const int MaxEvents = 32;
    const int EventSize = 2 * sizeof(long);
    // Keep the original offsets. Extra diagnostic slots follow the phase table.
    const int MarkStart = EventStart + MaxEvents * EventSize;
    const int MarkOrdinals = 4, FieldCount = 3;
    const int MarkSize = 3 * sizeof(long);
    const int ArmStart = MarkStart + MarkOrdinals * FieldCount * MarkSize;
    const int Header = ArmStart + 4 * sizeof(long); // enabled_us, disabled injections, click_us, click foreground
    readonly MemoryMappedFile map;
    readonly MemoryMappedViewAccessor view;
    readonly long epoch;
    readonly Func<long>? testClock;
    public ControlTrace Controls { get; }
    static long TraceOffset => Header + MaxItems * PhaseCount * sizeof(long);

    internal static long MapSize => TraceOffset + ControlTrace.Size
        + (ControlTrace.Ordinals - MarkOrdinals) * FieldCount * MarkSize;

    [System.Runtime.Versioning.SupportedOSPlatform("windows")]
    static MemoryMappedFile Open(string nonce, bool create)
    {
        string name = $"Local\\Lensweft-{Guid.ParseExact(nonce, "N"):N}-timings";
        return create
            ? MemoryMappedFile.CreateNew(name, MapSize)
            : MemoryMappedFile.OpenExisting(name);
    }

    [System.Runtime.Versioning.SupportedOSPlatform("windows")]
    public ChildTimings(string nonce, bool create = false) : this(Open(nonce, create), create) { }

    internal ChildTimings(MemoryMappedFile map, bool create, Func<long>? testClock = null)
    {
        this.testClock = testClock;
        this.map = map;
        view = map.CreateViewAccessor();
        epoch = create ? Stopwatch.GetTimestamp() : view.ReadInt64(Epoch);
        if (create) view.Write(Epoch, epoch);
        Controls = new(view, TraceOffset, ElapsedUs);
    }

    public long ElapsedUs() =>
        testClock?.Invoke() ?? Math.Max(1, Stopwatch.GetElapsedTime(epoch).Ticks / 10);

    // Only the fixture UI thread publishes events. A saturating count records
    // overflow and commits each complete entry after its fields are written.
    public void RecordFixtureEvent(FixtureEvent kind)
    {
        int count = view.ReadInt32(EventCount);
        if (count >= MaxEvents)
        {
            view.Write(EventCount, MaxEvents + 1);
            return;
        }
        int offset = EventStart + count * EventSize;
        view.Write(offset, (int)kind);
        view.Write(offset + sizeof(long), ElapsedUs());
        view.Write(EventCount, count + 1);
    }

    public FixtureLifecycle ReadFixtureLifecycle()
    {
        int count = view.ReadInt32(EventCount);
        var events = new List<FixtureEventSample>();
        for (int i = 0; i < Math.Clamp(count, 0, MaxEvents); i++)
        {
            int offset = EventStart + i * EventSize;
            var kind = (FixtureEvent)view.ReadInt32(offset);
            long elapsed = view.ReadInt64(offset + sizeof(long));
            if (Enum.IsDefined(kind) && elapsed > 0) events.Add(new(kind, elapsed));
        }
        return new(events, count > MaxEvents);
    }

    static long MarkOffset(int index) => index < MarkOrdinals * FieldCount
        ? MarkStart + index * MarkSize
        : TraceOffset + ControlTrace.Size + (index - MarkOrdinals * FieldCount) * MarkSize;

    // Single writer (the worker). Plain memory writes; they add no wait and no UIA/focus call.
    public int BeginSetValue(int ordinal, SetValueField field)
    {
        bool observing = Controls.Enabled;
        if (ordinal < 1 || ordinal > (observing ? ControlTrace.Ordinals : MarkOrdinals)
            || (uint)field >= FieldCount)
        {
            if (observing) Controls.WorkerLoss();
            return -1;
        }
        int index = (ordinal - 1) * FieldCount + (int)field;
        long offset = MarkOffset(index);
        if (observing && view.ReadInt64(offset) != 0) { Controls.WorkerLoss(); return -1; }
        view.Write(offset + 2 * sizeof(long), 0L);
        view.Write(offset + sizeof(long), ElapsedUs());
        view.Write(offset, (long)field + 1);
        return index;
    }

    public void EndSetValue(int index)
    {
        if (index < 0) return;
        long at = MarkOffset(index) + 2 * sizeof(long);
        if (Controls.Enabled && view.ReadInt64(at) != 0) { Controls.WorkerLoss(); return; }
        view.Write(at, ElapsedUs());
    }

    public IReadOnlyList<SetValueMark> ReadSetValueMarks()
    {
        var marks = new List<SetValueMark>();
        int ordinals = Controls.Enabled ? ControlTrace.Ordinals : MarkOrdinals;
        for (int index = 0; index < ordinals * FieldCount; index++)
        {
            long offset = MarkOffset(index);
            long field = view.ReadInt64(offset) - 1, start = view.ReadInt64(offset + sizeof(long));
            long returned = view.ReadInt64(offset + 2 * sizeof(long));
            if (field is < 0 or >= FieldCount || start <= 0) continue;
            marks.Add(new(index / FieldCount + 1, (SetValueField)field, start, returned > 0 ? returned : null));
        }
        return marks;
    }

    // Fixture UI thread only. Enabled is recorded when the button actually becomes enabled.
    public void RecordArmEnabled() => view.Write(ArmStart, ElapsedUs());

    public void RecordArmDisabledInjection() =>
        view.Write(ArmStart + sizeof(long), view.ReadInt64(ArmStart + sizeof(long)) + 1);

    // One click only: the foreground handle was sampled by the caller immediately before
    // this call, so the timestamp is taken after the sample, like the guard's samples.
    public bool RecordArmClick(long foreground)
    {
        if (view.ReadInt64(ArmStart + 2 * sizeof(long)) != 0) return false;
        view.Write(ArmStart + 3 * sizeof(long), foreground);
        view.Write(ArmStart + 2 * sizeof(long), ElapsedUs());
        return true;
    }

    public ArmRecord ReadArm()
    {
        long enabled = view.ReadInt64(ArmStart), click = view.ReadInt64(ArmStart + 2 * sizeof(long));
        return new(enabled > 0 ? enabled : null, (int)Math.Clamp(view.ReadInt64(ArmStart + sizeof(long)), 0, 1000),
            click > 0 ? click : null, view.ReadInt64(ArmStart + 3 * sizeof(long)));
    }

    static int Marker(ChildPhase phase) => phase < ChildPhase.FixtureBeforeWrite ? 0 : sizeof(long);
    static long Offset(int item, ChildPhase phase) =>
        Header + ((item - 1) * PhaseCount + (int)phase) * sizeof(long);

    public long Start(int item, ChildPhase phase)
    {
        if (item > MaxItems) return 0;
        view.Write(Marker(phase), (long)item * PhaseCount + (int)phase);
        return Stopwatch.GetTimestamp();
    }

    public void Finish(int item, ChildPhase phase, long start)
    {
        if (item > MaxItems) return;
        long elapsed = Stopwatch.GetTimestamp() - start;
        long offset = Offset(item, phase);
        view.Write(offset, view.ReadInt64(offset) + Math.Max(1, elapsed));
        view.Write(Marker(phase), 0L);
    }

    public double? Read(int item, ChildPhase phase)
    {
        long ticks = view.ReadInt64(Offset(item, phase));
        return ticks == 0 ? null : (double)ticks * 1000 / Stopwatch.Frequency;
    }

    public (int Item, ChildPhase Phase)? Active(bool fixture)
    {
        long marker = view.ReadInt64(fixture ? sizeof(long) : 0);
        return marker == 0 ? null : ((int)(marker / PhaseCount), (ChildPhase)(marker % PhaseCount));
    }

    public void Dispose()
    {
        view.Dispose();
        map.Dispose();
    }
}
