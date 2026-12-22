param([Parameter(Mandatory=$true)][string]$Work)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$evidence = Join-Path $Work 'evidence'
New-Item -ItemType Directory -Force $evidence | Out-Null
(Get-Date).ToUniversalTime().ToString('o') | Set-Content (Join-Path $evidence 'START')
try {
    $head = 'aad4dbcbe8ed019d963d049f0158e5ee4d6b5be9'
    $tree = 'ea25ab2e38fd737f99d5a73c070681b0d4a97331'
    if ($env:RUNNER_ARCH -ne 'X64' -or (git rev-parse HEAD) -ne $head -or (git write-tree) -ne $tree -or @(git diff --name-only).Count -ne 0) {
        throw 'Unexpected Windows architecture or diagnostic source identity.'
    }
    $rust = @(rustc +1.99.1 -vV)
    $rust | Set-Content (Join-Path $evidence 'rustc.txt')
    if ($LASTEXITCODE -ne 0 -or 'host: x86_64-pc-windows-msvc' -notin $rust) { throw 'Unexpected Rust host.' }
    "$head $tree $env:GITHUB_SHA $env:GITHUB_RUN_ID" | Set-Content (Join-Path $evidence 'IDENTITY')
    $build = Join-Path $evidence 'build.jsonl'
    cargo +1.99.1 test --locked -p lensweft-queue --test format5_r8_walreader --no-run --target x86_64-pc-windows-msvc --target-dir (Join-Path $Work 'target') --message-format=json 1> $build 2> (Join-Path $evidence 'build.stderr')
    if ($LASTEXITCODE -ne 0) { throw 'Build failed.' }
    $selected = @(Get-Content $build | ForEach-Object { ConvertFrom-Json $_ } | Where-Object {
        $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'format5_r8_walreader' -and $_.executable
    })
    if ($selected.Count -ne 1) { throw 'Ambiguous diagnostic PE.' }
    $exe = $selected[0].executable
    $hash = (Get-FileHash $exe -Algorithm SHA256).Hash
    $hash | Set-Content (Join-Path $evidence 'PE.sha256')
    $selector = 'bounded_wait_catches_a_short_reader_and_no_wait_stays_fast_under_a_long_one'
    function Invoke-Trial([string]$Name) {
        $env:F4D_R8_WR_OUT = Join-Path $evidence "$Name.tsv"
        & $exe --exact $selector *> (Join-Path $evidence "$Name.log")
        $LASTEXITCODE | Set-Content (Join-Path $evidence "$Name.rc")
    }
    Invoke-Trial 'untraced'
    & wpr -profiles *> (Join-Path $evidence 'wpr-profiles.txt')
    if ($LASTEXITCODE -ne 0) { throw 'WPR profiles unavailable.' }
    & wpr -start GeneralProfile -start FileIO *> (Join-Path $evidence 'wpr-start.txt')
    if ($LASTEXITCODE -ne 0) { throw 'WPR GeneralProfile/FileIO start failed.' }
    $etl = Join-Path $Work 'kernel.etl'
    try {
        Invoke-Trial 'traced-1'
        Invoke-Trial 'traced-2'
    } finally {
        & wpr -stop $etl *> (Join-Path $evidence 'wpr-stop.txt')
        if ($LASTEXITCODE -ne 0) { throw 'WPR stop failed.' }
    }
    $xml = Join-Path $Work 'kernel.xml'
    & tracerpt $etl -of XML -o $xml -y *> (Join-Path $evidence 'tracerpt.txt')
    if ($LASTEXITCODE -ne 0) { throw 'ETW XML conversion failed.' }
    & python -I (Join-Path $Work 'pr203-etw-filter.py') $xml $evidence > (Join-Path $evidence 'filtered-etw.jsonl')
    if ($LASTEXITCODE -ne 0) { throw 'Could not filter ETW evidence to the measured synthetic writer.' }
    if ((Get-FileHash $exe -Algorithm SHA256).Hash -ne $hash) { throw 'PE drift.' }
    $results = @(Get-ChildItem $evidence -Filter '*.rc' | Sort-Object Name | ForEach-Object {
        "$($_.BaseName)=$((Get-Content $_.FullName).Trim())"
    })
    $results | Set-Content (Join-Path $evidence 'RESULT')
    if ($results.Count -ne 3 -or @($results | Where-Object { $_ -notmatch '=0$' }).Count -ne 0) {
        throw "Original assertion RED: $($results -join ', ')"
    }
} finally {
    $env:F4D_R8_WR_OUT = $null
    (Get-Date).ToUniversalTime().ToString('o') | Set-Content (Join-Path $evidence 'STOP')
}
