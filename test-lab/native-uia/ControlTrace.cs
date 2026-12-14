using System.IO.MemoryMappedFiles;

enum FixturePart { Main, Employee, Amount, Receipt, Save }
enum ControlChange { Created, Destroyed, GotFocus, LostFocus, TextChanged }
sealed record ControlMark(FixturePart Part, ControlChange Change, int Generation, int? Alias, long ElapsedUs);
sealed record ObservationRetry(int Ordinal, int Attempt, long RetryUs, long? SampleUs, bool? Matched);
sealed record ReadbackMark(int Ordinal, long StartUs, long? SampleUs, bool? Matched, long? ReturnUs,
    List<ObservationRetry> Retries);
sealed record ControlReport(List<ControlMark> Marks, List<ReadbackMark> Readbacks,
    bool MarksTruncated, bool WorkerTruncated, bool Incomplete);

// One fixture UI writer, separate worker timestamps, supervisor reads only after join.
// Raw handles never leave the nonce-scoped map. Each handle creation starts a generation.
sealed class ControlTrace(MemoryMappedViewAccessor view, long offset, Func<long> clock)
{
    const int Capacity = 64, Stride = 32, Start = 32;
    public const int Ordinals = 6;
    const int WorkerStart = Start + Capacity * Stride;
    const int Attempts = 3;
    public const int Size = WorkerStart + Ordinals * Attempts * Stride;
    public bool Enabled => view.ReadInt32(offset) == 1;
    public void Enable() => view.Write(offset, 1);

    // Single worker. Only the existing read-only RPC catch can open another
    // sample slot. An unannounced second guard is still evidence loss.
    public void WorkerLoss() => view.Write(offset + 8, 1);

    long Slot(int ordinal, int attempt = 1) =>
        offset + WorkerStart + ((ordinal - 1) * Attempts + attempt - 1) * Stride;

    public void Retry(int ordinal, int attempt)
    {
        if (ordinal is < 1 or > Ordinals || attempt is < 2 or > Attempts) { WorkerLoss(); return; }
        long previous = Slot(ordinal, attempt - 1), next = Slot(ordinal, attempt);
        if (view.ReadInt64(Slot(ordinal) + 24) != 0 || view.ReadInt64(previous + 8) == 0 ||
            view.ReadInt64(previous + 16) != 1 || view.ReadInt64(next) != 0)
        {
            WorkerLoss();
            return;
        }
        view.Write(next, clock());
    }

    public void Readback(int ordinal, bool returned)
    {
        if (ordinal is < 1 or > Ordinals) { WorkerLoss(); return; }
        long slot = Slot(ordinal);
        bool started = view.ReadInt64(slot) != 0;
        if (started != returned || view.ReadInt64(slot + 24) != 0)
        {
            WorkerLoss();
            return;
        }
        view.Write(slot + (returned ? 24 : 0), clock());
    }

    public void Guard(int ordinal, long sampledUs, bool matched)
    {
        if (ordinal is < 1 or > Ordinals) { WorkerLoss(); return; }
        long slot = Slot(ordinal);
        if (view.ReadInt64(slot + 24) != 0) { WorkerLoss(); return; }
        for (int attempt = 2; attempt <= Attempts && view.ReadInt64(Slot(ordinal, attempt)) != 0; attempt++)
            slot = Slot(ordinal, attempt);
        if (view.ReadInt64(slot) == 0 || view.ReadInt64(slot + 8) != 0)
        {
            WorkerLoss();
            return;
        }
        view.Write(slot + 16, matched ? 1L : 0L);
        view.Write(slot + 8, sampledUs);
    }

    public void Mark(FixturePart part, ControlChange change, int generation, nint handle)
    {
        long at = clock();
        int count = view.ReadInt32(offset + 4);
        if (count >= Capacity)
        {
            view.Write(offset + 4, Capacity + 1);
            return;
        }
        long slot = offset + Start + count * Stride;
        view.Write(slot, at);
        view.Write(slot + 8, (long)handle);
        view.Write(slot + 16, generation);
        view.Write(slot + 20, (int)part);
        view.Write(slot + 24, (int)change);
        view.Write(offset + 4, count + 1);
    }

    public ControlReport Project(Func<long, int?> alias)
    {
        int count = view.ReadInt32(offset + 4);
        bool marksTruncated = count is < 0 or > Capacity;
        bool workerTruncated = view.ReadInt32(offset + 8) != 0;
        bool incomplete = marksTruncated || workerTruncated || count == 0;
        var marks = new List<ControlMark>();
        for (int i = 0; i < Math.Min(count, Capacity); i++)
        {
            long slot = offset + Start + i * Stride;
            long handle = view.ReadInt64(slot + 8);
            int? id = handle == 0 ? null : alias(handle);
            int generation = view.ReadInt32(slot + 16);
            incomplete |= id == null || generation < 1;
            marks.Add(new((FixturePart)view.ReadInt32(slot + 20), (ControlChange)view.ReadInt32(slot + 24),
                generation, id, view.ReadInt64(slot)));
        }
        var readbacks = new List<ReadbackMark>();
        for (int ordinal = 1; ordinal <= Ordinals; ordinal++)
        {
            long slot = Slot(ordinal);
            long start = view.ReadInt64(slot), sample = view.ReadInt64(slot + 8), end = view.ReadInt64(slot + 24);
            bool matched = view.ReadInt64(slot + 16) == 1;
            incomplete |= start <= 0 || sample < start || !matched;
            var retries = new List<ObservationRetry>();
            long last = sample;
            for (int attempt = 2; attempt <= Attempts; attempt++)
            {
                long next = Slot(ordinal, attempt), retry = view.ReadInt64(next);
                if (retry == 0) continue;
                long at = view.ReadInt64(next + 8);
                bool ok = view.ReadInt64(next + 16) == 1;
                incomplete |= retry < last || at < retry || !ok;
                retries.Add(new(ordinal, attempt, retry, at > 0 ? at : null, at > 0 ? ok : null));
                last = at;
            }
            incomplete |= end < last;
            if (start > 0)
                readbacks.Add(new(ordinal, start, sample > 0 ? sample : null, sample > 0 ? matched : null,
                    end > 0 ? end : null, retries));
        }
        return new(marks, readbacks, marksTruncated, workerTruncated, incomplete);
    }
}
