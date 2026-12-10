using System.Text;
using System.Text.Json;

sealed class RecordStore : IDisposable
{
    static readonly UTF8Encoding Utf8 = new(encoderShouldEmitUTF8Identifier: false, throwOnInvalidBytes: true);
    readonly string recordsPath;
    readonly FileStream ownership;

    public RecordStore(string directory)
    {
        Directory.CreateDirectory(directory);
        recordsPath = Path.Combine(directory, "lensweft-qa-records.jsonl");
        ownership = new FileStream(Path.Combine(directory, "lensweft-qa.lock"),
            FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None);
        try
        {
            string identity = Path.Combine(directory, "store.id");
            if (!File.Exists(identity))
            {
                using var file = new FileStream(identity, FileMode.CreateNew, FileAccess.Write, FileShare.None);
                file.Write(Utf8.GetBytes(Guid.NewGuid().ToString("N")));
                file.Flush(flushToDisk: true);
            }
            if (!Guid.TryParseExact(File.ReadAllText(identity, Utf8), "N", out _))
                throw new IOException("Invalid fixture identity.");
        }
        catch
        {
            ownership.Dispose();
            throw;
        }
    }

    // The native lab pins this physical file before granting its first Save.
    public void PrepareLabLog()
    {
        using var stream = new FileStream(recordsPath, FileMode.OpenOrCreate, FileAccess.Write, FileShare.None);
        stream.Flush(flushToDisk: true);
    }

    public List<string> Query(string employeeId)
    {
        if (string.IsNullOrWhiteSpace(employeeId))
            throw new ArgumentException("Employee ID is required.");
        Utf8.GetByteCount(employeeId);

        string contents;
        try
        {
            contents = Utf8.GetString(File.ReadAllBytes(recordsPath));
        }
        catch (FileNotFoundException)
        {
            return new();
        }

        var amounts = new List<string>();
        int start = 0;
        while (start < contents.Length)
        {
            int end = contents.IndexOf('\n', start);
            if (end < 0)
                throw new IOException("Fixture record has no terminating newline.");

            using var document = JsonDocument.Parse(contents.AsMemory(start, end - start));
            var row = document.RootElement;
            if (row.ValueKind != JsonValueKind.Object)
                throw new IOException("Malformed fixture record.");
            bool hasReceipt = row.TryGetProperty("Receipt", out var receipt);
            if (row.EnumerateObject().Count() != (hasReceipt ? 3 : 2) ||
                (hasReceipt && receipt.ValueKind != JsonValueKind.String) ||
                !row.TryGetProperty("EmployeeId", out var id) || id.ValueKind != JsonValueKind.String ||
                !row.TryGetProperty("Amount", out var amount) || amount.ValueKind != JsonValueKind.String ||
                string.IsNullOrWhiteSpace(id.GetString()))
                throw new IOException("Malformed fixture record.");

            string storedAmount = amount.GetString()!;
            if (string.Equals(id.GetString(), employeeId, StringComparison.Ordinal))
                amounts.Add(storedAmount);

            start = end + 1;
        }
        return amounts;
    }

    public int Save(string employeeId, string amount, bool crashAfterSave, string? receipt = null,
        ChildTimings? timings = null, int item = 0)
    {
        // Check the existing log before an append so invalid evidence cannot become a new success.
        long stamp = timings?.Start(item, ChildPhase.FixtureScan) ?? 0;
        int count = Query(employeeId).Count + 1;
        timings?.Finish(item, ChildPhase.FixtureScan, stamp);
        stamp = timings?.Start(item, ChildPhase.FixtureWrite) ?? 0;
        Utf8.GetByteCount(amount);
        string record = receipt is null
            ? JsonSerializer.Serialize(new { EmployeeId = employeeId, Amount = amount })
            : JsonSerializer.Serialize(new { EmployeeId = employeeId, Amount = amount, Receipt = receipt });
        byte[] bytes = Utf8.GetBytes(record + "\n");
        using (var stream = new FileStream(recordsPath, FileMode.Append, FileAccess.Write, FileShare.None))
        {
            stream.Write(bytes);
            timings?.Finish(item, ChildPhase.FixtureWrite, stamp);
            stamp = timings?.Start(item, ChildPhase.FixtureFlush) ?? 0;
            stream.Flush(flushToDisk: true);
        }
        timings?.Finish(item, ChildPhase.FixtureFlush, stamp);

        // Both entry points exit before acknowledging the flushed record.
        if (crashAfterSave)
            Environment.Exit(57);

        return count;
    }

    public void Dispose() => ownership.Dispose();
}
