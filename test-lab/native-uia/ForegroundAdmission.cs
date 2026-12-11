// Pre-intent foreground admission for the interactive path. One exact-bound-HWND sample is
// taken immediately before each durable uia-intent. Only an observed ExpectedWindow admits.
// No focus request, sleep, debounce, polling or retry exists here, and admission does not
// authorize any later mutation: the worker's own first-refusal guard, fencing, deadlines and
// recovery run unchanged afterwards. Hosted runs do not require foreground (hosted is not
// foreground acceptance); hosted regressions inject observations and are not native proof.
sealed class ForegroundNotReady(ForegroundRelation relation) : Exception("foreground_not_ready")
{
    public ForegroundRelation Relation { get; } = relation;
}

sealed record AdmissionEvidence(string Mode, string Outcome, ForegroundRelation? Relation, int? Ordinal, long? SampleUs, int Admitted);

static class AdmissionDecision
{
    // Admits only an observed exact match with the bound window. No foreground, another
    // window of the same process, another process, an unavailable owner or an unbound
    // window never admit.
    public static bool Admits(ForegroundRelation relation) => relation == ForegroundRelation.ExpectedWindow;
}

sealed partial class Lab
{
    Func<nint, uint, (nint Foreground, uint? Owner)>? admissionProbe;
    string admissionOutcome = "not_decided";
    ForegroundRelation? admissionRelation;
    int? admissionOrdinal;
    long? admissionSampleUs;
    int admitted;

    // Hosted regressions only: deterministic injected observation, not native evidence.
    public void UseAdmissionProbe(Func<nint, uint, (nint Foreground, uint? Owner)> probe) => admissionProbe = probe;

    bool AdmissionActive => !hosted || admissionProbe != null;

    void Admit(nint bound)
    {
        if (!AdmissionActive) return;
        stage = "foreground_admission";
        ForegroundSample sample;
        try
        {
            uint pid = (uint)fixture!.Id;
            if (admissionProbe == null) sample = ForegroundGuard.Observe(bound, pid, childTimings.ElapsedUs);
            else
            {
                var (foreground, owner) = admissionProbe(bound, pid);
                sample = ForegroundGuard.Observe(bound, pid, () => foreground, _ => owner, childTimings.ElapsedUs);
            }
        }
        catch { sample = new(childTimings.ElapsedUs(), ForegroundRelation.OwnerUnavailable); }
        admissionRelation = sample.Relation;
        admissionOrdinal = item;
        admissionSampleUs = sample.ElapsedUs;
        if (!AdmissionDecision.Admits(sample.Relation))
        {
            admissionOutcome = "not_ready";
            throw new ForegroundNotReady(sample.Relation);
        }
        admissionOutcome = "admitted";
        admitted++;
    }

    AdmissionEvidence AdmissionReport() => new(!AdmissionActive ? "off_hosted" : admissionProbe != null ? "injected" : "interactive",
        admissionOutcome, admissionRelation, admissionOrdinal, admissionSampleUs, admitted);
}
