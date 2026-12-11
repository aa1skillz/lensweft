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
    const int Size = 64;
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
        view.Write(0, 1);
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
            focus = new(point, lastMatchUs == 0 ? null : lastMatchUs, new(refusedUs, refused), new(recheckUs, recheck));
        }
        return new(ordinal, phase, reason, control, type, $"0x{view.ReadInt32(24):X8}", focus);
    }

    public void Dispose() { view.Dispose(); map.Dispose(); }
}
