param([Parameter(Mandatory=$true)][string]$Work)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$e = Join-Path $Work 'evidence'
$raw = Join-Path $Work 'raw'
New-Item -ItemType Directory -Force $e,$raw | Out-Null
(Get-Date).ToUniversalTime().ToString('o') | Set-Content "$e/START"
try {
    $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    if ($env:RUNNER_ARCH -ne 'X64' -or -not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Windows x64 elevated kernel capture rights required.'
    }
    $zstd = (Get-Command zstd.exe -ErrorAction Stop).Source
    $wpr = (Get-Command wpr.exe).Source
    $tracerpt = (Get-Command tracerpt.exe).Source
    $openssl = Get-Command openssl.exe -ErrorAction SilentlyContinue
    if ($openssl) { $openssl = $openssl.Source } else { $openssl = 'C:/Program Files/Git/usr/bin/openssl.exe' }
    if (-not (Test-Path $openssl)) { throw 'OpenSSL CMS encryption unavailable.' }
    $head = 'aad4dbcbe8ed019d963d049f0158e5ee4d6b5be9'
    $parent = '3c36aa0f16fa12724daeff90ef62d9f227bef0a5'
    $tree = 'ea25ab2e38fd737f99d5a73c070681b0d4a97331'
    if ((git rev-list --parents -n 1 HEAD) -ne "$head $parent" -or (git write-tree) -ne $tree -or @(git diff --name-only).Count -ne 0) {
        throw 'Incorrect source identity.'
    }
    if (@(Get-ChildItem Env: | Where-Object Name -Like 'F4D_*').Count -ne 0) { throw 'Unexpected fixture override.' }
    "$head $parent $tree $env:GITHUB_SHA $env:GITHUB_RUN_ID" | Set-Content "$e/IDENTITY"
    "admin=true runner=$env:RUNNER_ARCH image=$env:ImageOS version=$env:ImageVersion" | Set-Content "$e/PERMISSIONS"
    $rust = @(rustc +1.99.1 -vV)
    $rust | Set-Content "$e/rustc.txt"
    if ($LASTEXITCODE -ne 0 -or 'host: x86_64-pc-windows-msvc' -notin $rust) { throw 'Rust host mismatch.' }

    function Seal([string]$Path, [string]$Name) {
        $out = "$e/$Name.zst.cms"
        $packed = "$raw/$Name.zst"
        & $zstd -q -f -3 $Path -o $packed
        if ($LASTEXITCODE -ne 0) { throw "Compression failed for $Name." }
        & $openssl cms -encrypt -binary -aes256 -in $packed -outform DER -out $out "$Work/pr203-etl-recipient.cer"
        if ($LASTEXITCODE -ne 0 -or -not (Test-Path $out)) { throw "Encryption failed for $Name." }
        "$((Get-FileHash $Path).Hash) $((Get-FileHash $out).Hash)" | Set-Content "$e/$Name.sha256"
    }
    function Invoke-Trace([string]$Name, [scriptblock]$Command) {
        $etl = "$raw/$Name.etl"
        & $wpr -start GeneralProfile -start FileIO *> "$e/$Name-wpr-start.txt"
        if ($LASTEXITCODE -ne 0) { throw 'WPR start failed.' }
        try { & $Command } finally {
            & $wpr -stop $etl *> "$e/$Name-wpr-stop.txt"
            if ($LASTEXITCODE -ne 0 -or -not (Test-Path $etl)) { throw 'WPR did not produce ETL.' }
            Seal $etl "$Name.etl"
        }
    }
    function Decode([string]$Name) {
        & $tracerpt "$raw/$Name.etl" -lr -of XML -o "$raw/$Name.xml" -y *> "$e/$Name-decode.txt"
        if ($LASTEXITCODE -ne 0) { throw 'ETL preserved, decoder failed.' }
        Seal "$raw/$Name.xml" "$Name.xml"
    }
    Invoke-Trace 'preflight' {
        $bytes = [byte[]]::new(1048576)
        $stream = [IO.FileStream]::new("$raw/synthetic.bin", [IO.FileMode]::Create, [IO.FileAccess]::ReadWrite)
        try {
            $stream.Write($bytes, 0, $bytes.Length)
            $stream.Flush($true)
            Start-Sleep -Milliseconds 20
            $stream.Position = 0
            [void]$stream.Read($bytes, 0, $bytes.Length)
        } finally { $stream.Dispose() }
    }
    Decode 'preflight'
    & python -I "$Work/pr203-etl-preflight.py" "$raw/preflight.xml" "$e/PREFLIGHT.json"
    if ($LASTEXITCODE -ne 0) { throw 'Incomplete decoder preflight. No WAL batch executed.' }

    $build = "$raw/build.jsonl"
    & cargo +1.99.1 test --locked -p lensweft-queue --test format5_r8_walreader --no-run --target x86_64-pc-windows-msvc --target-dir "$Work/target" --message-format=json 1> $build 2> "$raw/build.stderr"
    if ($LASTEXITCODE -ne 0) { Seal "$raw/build.stderr" 'build.stderr'; throw 'MSVC build failed.' }
    $found = @(Get-Content $build | ForEach-Object { ConvertFrom-Json $_ } | Where-Object {
        $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'format5_r8_walreader' -and $_.executable
    })
    if ($found.Count -ne 1) { throw 'Ambiguous MSVC PE.' }
    $exe = $found[0].executable
    $hash = (Get-FileHash $exe).Hash
    $hash | Set-Content "$e/PE.sha256"
    function Invoke-Trial([string]$Name) {
        $env:F4D_R8_WR_OUT = "$e/$Name.tsv"
        & $exe --exact bounded_wait_catches_a_short_reader_and_no_wait_stays_fast_under_a_long_one *> "$e/$Name.log"
        $LASTEXITCODE | Set-Content "$e/$Name.rc"
    }
    Invoke-Trial 'untraced'
    for ($i = 1; $i -le 12; $i++) {
        $name = 'traced-{0:d2}' -f $i
        Invoke-Trace $name { Invoke-Trial $name }
        if ([int](Get-Content "$e/$name.rc") -ne 0) {
            Decode $name
            break
        }
    }
    if ((Get-FileHash $exe).Hash -ne $hash) { throw 'PE drift.' }
    $results = @(Get-ChildItem "$e/*.rc" | Sort-Object Name | ForEach-Object {
        "$($_.BaseName)=$((Get-Content $_.FullName).Trim())"
    })
    $results | Set-Content "$e/EXECUTION"
    if (@($results | Where-Object { $_ -notmatch '=0$' }).Count -gt 0) { throw 'Original RED preserved.' }
} finally {
    $env:F4D_R8_WR_OUT = $null
    (Get-Date).ToUniversalTime().ToString('o') | Set-Content "$e/STOP"
}
