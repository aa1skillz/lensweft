using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text.Json;
using Microsoft.Win32;

static class Program
{
    [MTAThread]
    static int Main(string[] args)
    {
        try
        {
            if (args is ["--worker", var pid, var ticks, var mode] && mode is "lab" or "hosted")
            {
                Adapter.Run(int.Parse(pid), long.Parse(ticks), mode == "lab");
                return 0;
            }
            bool hosted = args.Contains("--hosted");
            var inputs = args.Where(a => a != "--hosted").ToArray();
            int count = inputs.Length == 0 ? 1 : int.Parse(inputs.Single());
            if (count is not (1 or 100 or 1000)) throw new ArgumentException("Use 1, 100 or 1000.");
            string product = (string?)Registry.GetValue(
                @"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\ProductOptions", "ProductType", "") ?? "";
            using var self = Process.GetCurrentProcess();
            Console.WriteLine($"environment={(hosted ? "hosted" : "windows11-lab")} OS={Environment.OSVersion.Version} product={product} session={self.SessionId} count={count}");
            if (!hosted && (!OperatingSystem.IsWindowsVersionAtLeast(10, 0, 22000) ||
                product != "WinNT" || self.SessionId == 0 || !Environment.UserInteractive))
                throw new InvalidOperationException("Windows 11 interactive client session required.");
            using (var lab = new Lab(hosted, count))
                lab.Run();
            Console.WriteLine($"PASS {(hosted ? "hosted Windows" : "interactive Windows 11")} native UIA recovery count={count}");
            return 0;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"FAIL {ex.GetType().Name}: {ex.Message}");
            return 1;
        }
    }
}

sealed class Lab : IDisposable
{
    readonly bool hosted;
    readonly int count;
    readonly string bundle = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, ".."));
    readonly string nonce = Guid.NewGuid().ToString("N");
    readonly string run;
    readonly string store;
    readonly Dictionary<string, EventWaitHandle> signals = new();
    readonly Stopwatch runClock = Stopwatch.StartNew();
    readonly Stopwatch action = new();
    Process? fixture;
    Process? worker;

    public Lab(bool hosted, int count)
    {
        this.hosted = hosted;
        this.count = count;
        run = Directory.CreateTempSubdirectory("Lensweft-Uia-").FullName;
        store = Path.Combine(run, "store");
        Console.WriteLine($"evidence={run} commit={File.ReadAllText(Path.Combine(bundle, "BUILD_COMMIT")).Trim()}");
        foreach (var name in new[] { "ready", "entered", "permit-write", "flushed", "release", "ack" })
            signals.Add(name, new EventWaitHandle(false, EventResetMode.AutoReset, $"Local\\Lensweft-{nonce}-{name}"));
    }

    int Remaining()
    {
        int ms = (int)Math.Min(30_000 - action.Elapsed.TotalMilliseconds,
            TimeSpan.FromMinutes(20).TotalMilliseconds - runClock.Elapsed.TotalMilliseconds);
        if (ms <= 0) throw new TimeoutException("Action or run deadline expired.");
        return ms;
    }

    static Process Start(string exe, string[] args, bool input = false, bool output = false)
    {
        var info = new ProcessStartInfo(exe) { UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = input, RedirectStandardOutput = output };
        foreach (var arg in args) info.ArgumentList.Add(arg);
        return Process.Start(info) ?? throw new IOException($"Could not start {Path.GetFileName(exe)}.");
    }

    static void Stop(Process? process)
    {
        if (process == null || process.HasExited) return;
        process.Kill(entireProcessTree: true);
        if (!process.WaitForExit(5000)) throw new TimeoutException("Owned process did not exit.");
    }

    string Journal(int expected, params string[] args)
    {
        using var process = Start(Path.Combine(bundle, "lensweft-journal.exe"), args, output: true);
        try
        {
            var output = process.StandardOutput.ReadToEndAsync();
            if (!process.WaitForExit(Remaining())) throw new TimeoutException($"Journal {args[0]} timed out.");
            if (process.ExitCode != expected) throw new IOException($"Journal {args[0]} exited {process.ExitCode}: {output.GetAwaiter().GetResult()}");
            return output.GetAwaiter().GetResult().Trim();
        }
        finally { Stop(process); }
    }

    void Wait(string name)
    {
        while (!signals[name].WaitOne(Math.Min(100, Remaining())))
        {
            if (fixture!.HasExited || (worker?.HasExited ?? false))
                throw new IOException($"Owned process exited before {name}.");
        }
    }

    public void Run()
    {
        var employees = File.ReadLines(Path.Combine(bundle, "employee-amount.tsv")).Skip(1)
            .Take(count).Select(row => row.Split('\t')).ToArray();
        if (employees.Length != count || employees.Any(r => r.Length != 2) ||
            employees.Select(r => r[0]).Distinct().Count() != count)
            throw new InvalidDataException("Invalid synthetic employee manifest.");

        action.Restart();
        fixture = Start(Path.Combine(bundle, "fixture/LensweftQa.exe"),
            ["--store", store, "--uia-lab", nonce, employees[^1][0]]);
        Wait("ready");
        worker = Start(Environment.ProcessPath!, ["--worker", fixture.Id.ToString(),
            fixture.StartTime.ToUniversalTime().Ticks.ToString(CultureInfo.InvariantCulture), hosted ? "hosted" : "lab"], input: true);

        foreach (var row in employees)
        {
            action.Restart();
            string receipt = Journal(0, "uia-intent", run, store, row[0], row[1]);
            if (receipt.Length != 32 || !receipt.All(Uri.IsHexDigit)) throw new InvalidDataException("Invalid intent receipt.");
            worker.StandardInput.WriteLineAsync(JsonSerializer.Serialize(new SaveRequest(row[0], row[1], receipt)))
                .WaitAsync(TimeSpan.FromMilliseconds(Remaining())).GetAwaiter().GetResult();
            if (row[0] != employees[^1][0])
            {
                Wait("ack");
                continue;
            }
            // Keep the target in its handler before writing. A fresh verifier
            // must leave all intents uncertain while the target can still commit.
            Wait("entered");
            string live = Journal(2, "uia-recover", run, store);
            using var liveReport = JsonDocument.Parse(live);
            var attention = liveReport.RootElement.GetProperty("attention");
            if (attention.GetArrayLength() != count ||
                attention.EnumerateArray().Any(a => a.GetProperty("reason").GetString() != "target_unavailable"))
                throw new InvalidDataException("A live target supplied conclusive evidence.");
            signals["permit-write"].Set();
            Wait("flushed");
            if (signals["ack"].WaitOne(0) || worker.HasExited) throw new IOException("Invalid pre-ack fault boundary.");
            Stop(worker);
            if (fixture.HasExited) throw new IOException("Target died with worker.");
            Console.WriteLine($"worker_exited=true target_alive=true after_flush=true before_ack=true employee={row[0]}");
            signals["release"].Set();
            if (!signals["ack"].WaitOne(Remaining())) throw new TimeoutException("Target failed to finish its handler.");
        }

        if (!fixture.CloseMainWindow() || !fixture.WaitForExit(Remaining()) || fixture.ExitCode != 0)
            throw new IOException("Target did not close cleanly.");
        for (int pass = 1; pass <= 2; pass++)
        {
            string report = Journal(0, "uia-recover", run, store);
            File.WriteAllText(Path.Combine(run, $"recovery-{pass}.json"), report);
            Console.WriteLine(report);
            using var json = JsonDocument.Parse(report);
            var result = json.RootElement;
            if (new[] { "rows", "verified", "intents" }.Any(p => result.GetProperty(p).GetInt32() != count) ||
                result.GetProperty("duplicates").GetInt32() != 0 || result.GetProperty("unexpected_rows").GetInt32() != 0 ||
                result.GetProperty("attention").GetArrayLength() != 0)
                throw new InvalidDataException("Unexpected reconciliation totals.");
        }
    }

    public void Dispose()
    {
        try { Stop(worker); }
        finally
        {
            try { Stop(fixture); }
            finally
            {
                worker?.Dispose();
                fixture?.Dispose();
                foreach (var signal in signals.Values) signal.Dispose();
            }
        }
    }
}
