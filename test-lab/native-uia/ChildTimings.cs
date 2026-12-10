using System.Diagnostics;
using System.IO.MemoryMappedFiles;

enum ChildPhase
{
    UiaResolve, UiaSet, UiaRead, UiaInvoke,
    FixtureBeforeWrite, FixtureScan, FixtureWrite, FixtureFlush, FixtureBeforeAck, FixtureAck,
}

// One writer for the worker phases and one for the fixture phases. The supervisor
// reads after joining both. Store only durations and ordinal/stage markers.
sealed class ChildTimings : IDisposable
{
    const int MaxItems = 1000;
    static readonly int PhaseCount = Enum.GetValues<ChildPhase>().Length;
    const int Header = 2 * sizeof(long);
    readonly MemoryMappedFile map;
    readonly MemoryMappedViewAccessor view;

    public ChildTimings(string nonce, bool create = false)
    {
        string name = $"Local\\Lensweft-{Guid.ParseExact(nonce, "N"):N}-timings";
        map = create
            ? MemoryMappedFile.CreateNew(name, Header + MaxItems * PhaseCount * sizeof(long))
            : MemoryMappedFile.OpenExisting(name);
        view = map.CreateViewAccessor();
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
