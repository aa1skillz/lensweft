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
            if (row.ValueKind != JsonValueKind.Object || row.EnumerateObject().Count() != 2 ||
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

    public int Save(string employeeId, string amount, bool crashAfterSave)
    {
        // Check the existing log before an append so invalid evidence cannot become a new success.
        int count = Query(employeeId).Count + 1;
        Utf8.GetByteCount(amount);
        byte[] bytes = Utf8.GetBytes(JsonSerializer.Serialize(new { EmployeeId = employeeId, Amount = amount }) + "\n");
        using (var stream = new FileStream(recordsPath, FileMode.Append, FileAccess.Write, FileShare.None))
        {
            stream.Write(bytes);
            stream.Flush(flushToDisk: true);
        }

        // Both entry points exit before acknowledging the flushed record.
        if (crashAfterSave)
            Environment.Exit(57);

        return count;
    }

    public void Dispose() => ownership.Dispose();
}
