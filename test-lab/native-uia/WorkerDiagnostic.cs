using System.ComponentModel;
using System.IO;
using System.IO.MemoryMappedFiles;
using System.Runtime.InteropServices;
using System.Windows.Automation;

// Only closed enums and bounded ordinals cross this channel. Never exception
// messages, stacks, titles, paths, HWND/PID, AutomationId strings or field values.
enum UiaReason
{
    None, ProcessLookup, ProcessIdentityRead, ProcessStartMismatch, ProcessSessionMismatch, ProcessImageMismatch,
    WindowEnumeration, WindowMissing, WindowAmbiguous, WindowHandleMismatch, TargetState, TargetExited, ForegroundRead, ForegroundMismatch,
    RootFromHandle, RootProperties, RootProcessMismatch, RootTypeMismatch, RootNameMismatch, RootDisabled,
    FieldSearch, FieldProperties, FieldAmbiguous, FieldSetMismatch,
    ControlProperties, ControlProcessMismatch, ControlTypeMismatch, ControlDisabled, ControlOffscreen, ControlPassword,
    ValuePatternResolution, ValuePatternProperties, FieldReadOnly, ValueRead, ValueMismatch,
    SaveSearch, SaveMissing, SaveAmbiguous, InvokePatternResolution,
    RequestRead, RequestDecode, FenceAccept, FenceStall, FenceCheck, SetValue, Invoke,
    GrantRedeem,
}
enum UiaControl { None, Root, EmployeeId, Amount, Receipt, SaveButton }
enum WorkerPhase { Startup, Request, UiaResolve, UiaSet, UiaRead, UiaInvoke }
enum SafeException { Other, InvalidOperationException, IOException, COMException, ElementNotAvailableException,
    ElementNotEnabledException, ArgumentException, TimeoutException, Win32Exception, ScopeException }

sealed record WorkerFailure(int Ordinal, WorkerPhase Phase, UiaReason Reason, UiaControl Control,
    SafeException Type, string Hresult, ForegroundFailure? Foreground = null);

sealed class DiagnosticContext
{
    public int Ordinal { get; set; }
    public WorkerPhase Phase { get; set; }
    public ForegroundFailure? Foreground { get; set; }
    public UiaReason Reason { get; private set; }
    public UiaControl Control { get; private set; }

    public void At(UiaReason reason, UiaControl control = UiaControl.None)
    { Reason = reason; Control = control; }

    public void Require(bool condition, UiaReason reason, int scopeCode = 0)
    {
        if (condition) return;
        Reason = reason;
        if (scopeCode != 0) throw new ScopeException(scopeCode, reason.ToString());
        throw new InvalidOperationException(reason.ToString());
    }

    public WorkerFailure Capture(Exception ex) => new(Math.Clamp(Ordinal, 0, 1000), Phase, Reason, Control,
        ExceptionKind(ex), $"0x{ex.HResult:X8}", Foreground);

    static SafeException ExceptionKind(Exception ex) => ex switch
    {
        ScopeException => SafeException.ScopeException,
        ElementNotAvailableException => SafeException.ElementNotAvailableException,
        ElementNotEnabledException => SafeException.ElementNotEnabledException,
        COMException => SafeException.COMException,
        Win32Exception => SafeException.Win32Exception,
        InvalidOperationException => SafeException.InvalidOperationException,
        IOException => SafeException.IOException,
        ArgumentException => SafeException.ArgumentException,
        TimeoutException => SafeException.TimeoutException,
        _ => SafeException.Other,
    };
}

// One supervisor-created map per worker, including refusal probes. No competing
// writers. Read only after that worker has joined; commit marker is written last.
// This channel is diagnostic only: never an acknowledgement or retry authority.
sealed class WorkerDiagnostic : IDisposable
{
    const int Size = 256;
    // Bytes 0..63 are the original record. Raw-handle lookups follow: three 48-byte
    // slots (expected, refused, recheck), an equality flag and a section marker.
    const int WindowBase = 64, LookupSize = 48, EqualFlag = WindowBase + 3 * LookupSize, WindowMarker = EqualFlag + 4;
    readonly MemoryMappedFile map;
    readonly MemoryMappedViewAccessor view;
    public WorkerDiagnostic(string token, bool create = false)
    {
        string name = $"Local\\Lensweft-{Guid.ParseExact(token, "N"):N}-diagnostic";
        map = create ? MemoryMappedFile.CreateNew(name, Size) : MemoryMappedFile.OpenExisting(name);
        view = map.CreateViewAccessor(0, Size);
    }

    public void Write(WorkerFailure failure)
    {
        view.Write(0, 0);
        view.Write(4, failure.Ordinal);
        view.Write(8, (int)failure.Phase);
        view.Write(12, (int)failure.Reason);
        view.Write(16, (int)failure.Control);
        view.Write(20, (int)failure.Type);
        view.Write(24, Convert.ToInt32(failure.Hresult[2..], 16));
        var focus = failure.Foreground;
        view.Write(28, focus == null ? 0 : (int)focus.ResolvePoint + 1);
        view.Write(32, focus?.LastMatchUs ?? 0);
        view.Write(40, focus?.Refused.ElapsedUs ?? 0);
        view.Write(48, focus?.Recheck.ElapsedUs ?? 0);
        view.Write(56, (int)(focus?.Refused.Relation ?? 0));
        view.Write(60, (int)(focus?.Recheck.Relation ?? 0));
        var windows = focus?.Windows;
        WriteLookup(0, windows?.Expected);
        WriteLookup(1, windows?.Refused);
        WriteLookup(2, windows?.Recheck);
        view.Write(EqualFlag, windows?.RefusedEqualsRecheck == true ? 1 : 0);
        view.Write(WindowMarker, windows == null ? 0 : 1);
        view.Write(0, 1);
    }

    void WriteLookup(int slot, RawLookup? lookup)
    {
        int offset = WindowBase + slot * LookupSize;
        if (lookup is not { } l) { view.Write(offset + 40, 0); return; }
        view.Write(offset, l.Hwnd);
        view.Write(offset + 8, l.LookupUs);
        view.Write(offset + 16, l.Root);
        view.Write(offset + 24, l.Owner);
        view.Write(offset + 32, (l.Exists ? 1 : 0) | (l.Visible ? 2 : 0));
        view.Write(offset + 36, (int)l.RootKind | (int)l.OwnerKind << 8);
        view.Write(offset + 40, 1);
    }

    // A malformed or incomplete lookup section drops only that section.
    ForegroundWindows? ReadWindows()
    {
        if (view.ReadInt32(WindowMarker) != 1) return null;
        var slots = new RawLookup?[3];
        for (int slot = 0; slot < 3; slot++)
        {
            int offset = WindowBase + slot * LookupSize;
            int present = view.ReadInt32(offset + 40);
            if (present == 0) continue;
            int flags = view.ReadInt32(offset + 32), kinds = view.ReadInt32(offset + 36);
            var root = (RawLinkKind)(kinds & 0xff);
            var owner = (RawLinkKind)((kinds >> 8) & 0xff);
            long hwnd = view.ReadInt64(offset), at = view.ReadInt64(offset + 8);
            long rootHandle = view.ReadInt64(offset + 16), ownerHandle = view.ReadInt64(offset + 24);
            if (present != 1 || hwnd == 0 || at <= 0 || (flags & ~3) != 0 || (kinds >> 16) != 0 ||
                !Enum.IsDefined(root) || !Enum.IsDefined(owner) ||
                (root != RawLinkKind.Fixture && rootHandle != 0) || (owner != RawLinkKind.Fixture && ownerHandle != 0))
                return null;
            slots[slot] = new(hwnd, at, (flags & 1) != 0, (flags & 2) != 0, rootHandle, root, ownerHandle, owner);
        }
        int equal = view.ReadInt32(EqualFlag);
        return slots[0] is { } expected && equal is 0 or 1 ? new(expected, slots[1], slots[2], equal == 1) : null;
    }

    public WorkerFailure? Read()
    {
        if (view.ReadInt32(0) != 1) return null;
        int ordinal = view.ReadInt32(4);
        var phase = (WorkerPhase)view.ReadInt32(8);
        var reason = (UiaReason)view.ReadInt32(12);
        var control = (UiaControl)view.ReadInt32(16);
        var type = (SafeException)view.ReadInt32(20);
        if (ordinal is < 0 or > 1000 || !Enum.IsDefined(phase) || !Enum.IsDefined(reason) ||
            !Enum.IsDefined(control) || !Enum.IsDefined(type)) return null;

        int rawPoint = view.ReadInt32(28);
        ForegroundFailure? focus = null;
        if (rawPoint != 0)
        {
            var point = (ResolvePoint)(rawPoint - 1);
            long lastMatchUs = view.ReadInt64(32), refusedUs = view.ReadInt64(40), recheckUs = view.ReadInt64(48);
            var refused = (ForegroundRelation)view.ReadInt32(56);
            var recheck = (ForegroundRelation)view.ReadInt32(60);
            if (reason != UiaReason.ForegroundMismatch || !Enum.IsDefined(point) ||
                !Enum.IsDefined(refused) || refused == ForegroundRelation.ExpectedWindow ||
                !Enum.IsDefined(recheck) || lastMatchUs < 0 || refusedUs <= 0 ||
                lastMatchUs > refusedUs || recheckUs < refusedUs) return null;
            focus = new(point, lastMatchUs == 0 ? null : lastMatchUs, new(refusedUs, refused), new(recheckUs, recheck), ReadWindows());
        }
        return new(ordinal, phase, reason, control, type, $"0x{view.ReadInt32(24):X8}", focus);
    }

    public void Dispose() { view.Dispose(); map.Dispose(); }
}
