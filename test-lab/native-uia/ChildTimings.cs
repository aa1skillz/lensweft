using System.Diagnostics;
using System.IO.MemoryMappedFiles;

enum ChildPhase
{
    UiaResolve, UiaSet, UiaRead, UiaInvoke,
    FixtureBeforeWrite, FixtureScan, FixtureWrite, FixtureFlush, FixtureBeforeAck, FixtureAck,
}

enum FixtureEvent { ShownReady, Activated, Deactivated }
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
    const int Header = EventStart + MaxEvents * EventSize;
    readonly MemoryMappedFile map;
    readonly MemoryMappedViewAccessor view;
    readonly long epoch;

    public ChildTimings(string nonce, bool create = false)
    {
        string name = $"Local\\Lensweft-{Guid.ParseExact(nonce, "N"):N}-timings";
        map = create
            ? MemoryMappedFile.CreateNew(name, Header + MaxItems * PhaseCount * sizeof(long))
            : MemoryMappedFile.OpenExisting(name);
        view = map.CreateViewAccessor();
        epoch = create ? Stopwatch.GetTimestamp() : view.ReadInt64(Epoch);
        if (create) view.Write(Epoch, epoch);
    }

    public long ElapsedUs() =>
        Math.Max(1, Stopwatch.GetElapsedTime(epoch).Ticks / 10);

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
