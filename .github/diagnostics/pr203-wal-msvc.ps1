param(
    [Parameter(Mandatory = $true)][string]$Checkout,
    [Parameter(Mandatory = $true)][string]$Evidence,
    [Parameter(Mandatory = $true)][string]$BuildRoot,
    [ValidateRange(12, 100)][int]$Repetitions = 24,
    [string]$ProbeTree
)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Native Windows is required.' }
$Checkout = (Resolve-Path $Checkout).Path
$Evidence = [IO.Path]::GetFullPath($Evidence)
if (Test-Path $Evidence) { throw 'Use a fresh evidence directory outside the checkout.' }
if ($Evidence.StartsWith($Checkout.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Evidence must be outside the checkout.'
}
New-Item -ItemType Directory -Path $Evidence | Out-Null
$head = 'aad4dbcbe8ed019d963d049f0158e5ee4d6b5be9'
$parent = '3c36aa0f16fa12724daeff90ef62d9f227bef0a5'
$tree = 'dc1124cdbb629ae7d94a5d932c9da6756d41a2f3'
$file = 'crates/lensweft-queue/tests/format5_r8_walreader.rs'
$harness = 'format5_r8_walreader'
$selector = 'bounded_wait_catches_a_short_reader_and_no_wait_stays_fast_under_a_long_one'
$target = 'x86_64-pc-windows-msvc'
$oldTrace = $env:F4D_R8_WR_OUT
$env:F4D_R8_WR_OUT = $null

function Invoke-HarnessBuild([string]$Mode) {
    $output = Join-Path $Evidence "$Mode-build.jsonl"
    & cargo +1.99.1 test --locked -p lensweft-queue --test $harness --target $target --target-dir (Join-Path $BuildRoot "target-$Mode") --no-run --message-format=json 1> $output 2> (Join-Path $Evidence "$Mode-build.stderr")
    if ($LASTEXITCODE -ne 0) { throw "$Mode build failed with exit $LASTEXITCODE." }
    $executables = @(Get-Content $output | ForEach-Object { ConvertFrom-Json $_ } |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq $harness -and $_.executable } |
        Select-Object -ExpandProperty executable)
    if ($executables.Count -ne 1) { throw 'Expected exactly one compiled harness.' }
    return $executables[0]
}

function Assert-SourceState {
    if ((git rev-list --parents -n 1 HEAD) -ne "$head $parent" -or
        (git rev-parse 'HEAD^{tree}') -ne $tree -or
        (git diff --name-only $parent $head) -ne $file) { throw 'Candidate identity check failed.' }
    if ($ProbeTree) {
        if ((git write-tree) -ne $ProbeTree -or @(git diff --name-only).Count -ne 0 -or
            @(git ls-files --others --exclude-standard).Count -ne 0) { throw 'Probe worktree tree mismatch.' }
    } elseif (@(git status --porcelain).Count -ne 0) {
        throw 'Control checkout is not clean.'
    }
}

Push-Location $Checkout
try {
    (Get-Date).ToUniversalTime().ToString('o') | Set-Content (Join-Path $Evidence 'START')
    Assert-SourceState
    $toolchain = @(rustc +1.99.1 -vV)
    if ($LASTEXITCODE -ne 0 -or "host: $target" -notin $toolchain) { throw 'Pinned Windows x64 MSVC toolchain is required.' }
    $toolchain | Set-Content (Join-Path $Evidence 'rustc.txt')
    Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber |
        ConvertTo-Json | Set-Content (Join-Path $Evidence 'os.json')
    "runner=$env:RUNNER_ARCH image=$env:ImageOS version=$env:ImageVersion run=$env:GITHUB_RUN_ID attempt=$env:GITHUB_RUN_ATTEMPT workflow_head=$env:GITHUB_SHA" |
        Set-Content (Join-Path $Evidence 'HOSTED')
    $lock = (Get-FileHash Cargo.lock -Algorithm SHA256).Hash
    "$head $parent $tree" | Set-Content (Join-Path $Evidence 'IDENTITY')
    (git write-tree) | Set-Content (Join-Path $Evidence 'TESTED-TREE')
    git diff --cached --name-status | Set-Content (Join-Path $Evidence 'PROBE-PATHS')

    $exe = Invoke-HarnessBuild 'candidate'
    $exeHash = (Get-FileHash $exe -Algorithm SHA256).Hash
    $exeHash | Set-Content (Join-Path $Evidence 'candidate-PE.sha256')
    & $exe *> (Join-Path $Evidence 'harness.log')
    $harnessExit = $LASTEXITCODE
    $harnessExit | Set-Content (Join-Path $Evidence 'harness.rc')
    $env:F4D_R8_WR_OUT = Join-Path $Evidence 'stress-timing.tsv'
    $red = @()
    for ($i = 1; $i -le $Repetitions; $i++) {
        & $exe --exact $selector *> (Join-Path $Evidence "stress-$i.log")
        if ($LASTEXITCODE -ne 0) { $red += $i }
    }
    $env:F4D_R8_WR_OUT = $null
    if ((Get-FileHash $exe -Algorithm SHA256).Hash -ne $exeHash) { throw 'Candidate executable drift.' }

    $original = [IO.File]::ReadAllBytes((Join-Path $Checkout $file))
    $code = [Text.Encoding]::UTF8.GetString($original)
    $old = 'set_wal_retry_for_tests(Some(40));'
    if ([regex]::Matches($code, [regex]::Escape($old)).Count -ne 1) { throw 'Unexpected negative-control mutation scope.' }
    try {
        [IO.File]::WriteAllBytes((Join-Path $Checkout $file), [Text.Encoding]::UTF8.GetBytes($code.Replace($old, 'set_wal_retry_for_tests(Some(0));')))
        $negative = Invoke-HarnessBuild 'zero-retry'
        & $negative --exact $selector *> (Join-Path $Evidence 'negative.log')
        if ($LASTEXITCODE -ne 101 -or
            -not (Select-String 'the bounded wait outlasted the short reader:.*bounded40_busy=true' (Join-Path $Evidence 'negative.log') -Quiet)) {
            throw 'Zero-retry control did not fail at the expected busy assertion.'
        }
    } finally {
        [IO.File]::WriteAllBytes((Join-Path $Checkout $file), $original)
    }
    Assert-SourceState
    if ((Get-FileHash Cargo.lock -Algorithm SHA256).Hash -ne $lock) { throw 'Lock drift.' }
    if ($harnessExit -ne 0 -or $red.Count -gt 0) {
        throw "Candidate RED. Harness exit $harnessExit; failed stress iterations: $($red -join ', ')."
    }
    "PASS: 3/3 original harness; $Repetitions/$Repetitions stress; expected zero-retry RED." | Set-Content (Join-Path $Evidence 'RESULT')
} catch {
    "FAIL or BLOCKED: $($_.Exception.Message)" | Set-Content (Join-Path $Evidence 'RESULT')
    throw
} finally {
    $env:F4D_R8_WR_OUT = $oldTrace
    (Get-Date).ToUniversalTime().ToString('o') | Set-Content (Join-Path $Evidence 'STOP')
    Pop-Location
}
