using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.Text.Json;

sealed class DeadlineExpired(string budget) : TimeoutException
{
    public string Budget { get; } = budget;
}

sealed class RunMeasurements(int count)
{
    static readonly string[] JournalPhases = [
        "journal_preflight", "journal_prepare", "journal_commit", "journal_receipt", "journal_close",
        "recovery_observe", "recovery_commit",
    ];
    readonly Dictionary<string, List<double>> samples = new();
    readonly List<Progress> progress = new();
    public string? ActiveJournalPhase { get; private set; }

    public void Record(string phase, double milliseconds)
    {
        if (!samples.TryGetValue(phase, out var series))
            samples.Add(phase, series = new());
        if (series.Count < Math.Max(count, 3)) series.Add(milliseconds);
    }

    public void JournalTrace(string stderr)
    {
        ActiveJournalPhase = null;
        foreach (string line in stderr.Split('\n'))
        {
            if (line.TrimEnd().Split(' ') is not ["timing", var phase, var value] ||
                !JournalPhases.Contains(phase)) continue;
            if (value == "started")
                ActiveJournalPhase = phase;
            else if (long.TryParse(value, NumberStyles.None, CultureInfo.InvariantCulture, out long microseconds))
            {
                ActiveJournalPhase = null;
                Record(phase, microseconds / 1000.0);
            }
        }
    }

    public void ProgressAt(int acknowledged, double elapsed, Process self, Process? worker, Process? fixture)
    {
        progress.Add(new(acknowledged, elapsed, Counters.Read(self), Counters.Read(worker), Counters.Read(fixture)));
        Console.WriteLine(FormattableString.Invariant($"progress acknowledged={acknowledged}/{count} elapsed_ms={elapsed:F0}"));
    }

    public object Snapshot(ChildTimings child, int acknowledged, int currentItem, bool quiescent)
    {
        var active = new Dictionary<string, object>();
        var unfinishedItem = new Dictionary<string, double>();
        if (quiescent)
        {
            var worker = child.Active(fixture: false);
            var fixture = child.Active(fixture: true);
            if (worker is { } w) active.Add("worker", new { w.Item, w.Phase });
            if (fixture is { } f) active.Add("fixture", new { f.Item, f.Phase });
            foreach (var phase in Enum.GetValues<ChildPhase>())
            {
                var pending = phase >= ChildPhase.FixtureBeforeWrite ? fixture : worker;
                string name = JsonNamingPolicy.SnakeCaseLower.ConvertName(phase.ToString());
                if (currentItem > acknowledged && pending != (currentItem, phase) &&
                    child.Read(currentItem, phase) is { } measured)
                    unfinishedItem.Add(name, Math.Round(measured, 3));
                for (int item = 1; item <= acknowledged; item++)
                {
                    if (pending == (item, phase)) continue;
                    if (child.Read(item, phase) is { } ms) Record(name, ms);
                }
            }
        }
        return new
        {
            StagesMs = samples.ToDictionary(entry => entry.Key, entry => Percentiles(entry.Value)),
            Progress = progress,
            ActiveChildStages = active,
            UnacknowledgedItemStagesMs = unfinishedItem,
        };
    }

    static object Percentiles(List<double> values)
    {
        values.Sort();
        double At(int rank) => Math.Round(values[(values.Count * rank + 99) / 100 - 1], 3);
        return new { Samples = values.Count, P50 = At(50), P95 = At(95), P99 = At(99), Total = Math.Round(values.Sum(), 3) };
    }

    sealed record Progress(int Acknowledged, double ElapsedMs, Counters? Supervisor, Counters? Worker, Counters? Fixture);

    sealed record Counters(int Handles, int Threads, long PrivateBytes, long WorkingSetBytes, double CpuMs)
    {
        public static Counters? Read(Process? process)
        {
            if (process == null) return null;
            try
            {
                process.Refresh();
                if (process.HasExited) return null;
                var threads = process.Threads;
                foreach (ProcessThread thread in threads) thread.Dispose();
                return new(process.HandleCount, threads.Count, process.PrivateMemorySize64,
                    process.WorkingSet64, process.TotalProcessorTime.TotalMilliseconds);
            }
            catch (Exception ex) when (ex is InvalidOperationException or Win32Exception) { return null; }
        }
    }
}
