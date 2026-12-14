using System.Runtime.InteropServices;

static class UiaObservation
{
    // RPC_E_SYS_CALL_FAILED was observed during hosted UIA discovery.
    // Only callers that read provider state may repeat the call.
    public static T Read<T>(Func<T> observe, Action<int>? onRetry = null)
    {
        const int rpcSystemCallFailed = unchecked((int)0x80010100);
        for (int attempt = 1; ; attempt++)
        {
            try { return observe(); }
            catch (COMException ex) when (ex.HResult == rpcSystemCallFailed && attempt < 3)
            {
                onRetry?.Invoke(attempt + 1);
                Console.Error.WriteLine($"UIA observation retry {attempt} hr=0x{ex.HResult:X8}");
                Thread.Sleep(25 * attempt);
            }
        }
    }
}
