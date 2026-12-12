using System.ComponentModel;
using System.Diagnostics;
using System.IO;

// Spends the attempt's durable one-use grant in the journal immediately before
// its first target mutation. Exit 0 is the only admission. A refusal, a missing
// journal binding, a failed start or a deadline all refuse before SetValue; a
// grant that was spent but not followed by a mutation stays unredeemable and
// unretryable, which recovery reports as Attention.
static class DurableGrant
{
    const int DeadlineMs = 10_000;

    public static void Redeem(SaveRequest request)
    {
        if (request.Journal is not { Length: > 0 } directory || !Path.IsPathFullyQualified(directory))
            throw new ScopeException(6, "Durable grant journal binding missing.");
        string journal = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "../lensweft-journal.exe"));
        var info = new ProcessStartInfo(journal)
        {
            UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardOutput = true, RedirectStandardError = true,
        };
        foreach (string argument in new[] { "uia-redeem", directory, request.Receipt, request.Employee, request.Amount })
            info.ArgumentList.Add(argument);
        Process process;
        try { process = Process.Start(info) ?? throw new ScopeException(6, "Durable grant journal did not start."); }
        catch (Win32Exception) { throw new ScopeException(6, "Durable grant journal did not start."); }
        using (process)
        {
            // Drain both pipes so a chatty failure cannot block the journal.
            _ = process.StandardOutput.ReadToEndAsync();
            _ = process.StandardError.ReadToEndAsync();
            if (!process.WaitForExit(DeadlineMs))
            {
                try { process.Kill(); }
                catch (Exception ex) when (ex is InvalidOperationException or Win32Exception) { }
                process.WaitForExit(2000);
                throw new ScopeException(6, "Durable grant redemption deadline.");
            }
            if (process.ExitCode != 0) throw new ScopeException(6, "Durable grant refused.");
        }
    }
}
