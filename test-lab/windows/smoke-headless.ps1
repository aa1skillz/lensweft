$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

$fixture = Join-Path $PSScriptRoot 'bin/Release/net8.0-windows/LensweftQa.dll'
if (-not (Test-Path -LiteralPath $fixture -PathType Leaf)) {
    throw 'Build LensweftQa.csproj in Release before running this smoke.'
}

$store = Join-Path ([IO.Path]::GetTempPath()) "LensweftQaSmoke-$([Guid]::NewGuid())"
$records = Join-Path $store 'lensweft-qa-records.jsonl'

function Invoke-Fixture {
    param([string[]] $Operation, [int] $ExpectedExit = 0)

    $result = @(& dotnet $fixture --store $store @Operation)
    if ($LASTEXITCODE -ne $ExpectedExit) {
        throw "Fixture $($Operation[0]) exited $LASTEXITCODE, expected $ExpectedExit"
    }
    $result
}

function Assert-Query {
    param([string] $EmployeeId, [string[]] $ExpectedAmounts)

    $result = Invoke-Fixture -Operation @('--query-record', $EmployeeId) | ConvertFrom-Json
    if ($result.Count -ne $ExpectedAmounts.Count -or $result.Amounts.Count -ne $ExpectedAmounts.Count) {
        throw "Wrong record count for $EmployeeId"
    }
    for ($index = 0; $index -lt $ExpectedAmounts.Count; $index++) {
        if ($result.Amounts[$index] -cne $ExpectedAmounts[$index]) {
            throw "Wrong amount at index $index for $EmployeeId"
        }
    }
}

try {
    Assert-Query -EmployeeId '00123' -ExpectedAmounts @()
    if (Test-Path -LiteralPath $records) {
        throw 'Query created a business record file'
    }

    $firstAmount = '0008.50'
    $secondAmount = '12.30 "QA"; Δ'
    $null = Invoke-Fixture -Operation @('--save-record', '00123', $firstAmount, '--crash-after-save') -ExpectedExit 57
    Assert-Query -EmployeeId '00123' -ExpectedAmounts @($firstAmount)
    Assert-Query -EmployeeId '123' -ExpectedAmounts @()

    $null = Invoke-Fixture -Operation @('--save-record', '123', '99.00')
    $null = Invoke-Fixture -Operation @('--save-record', '00123', $secondAmount)
    Assert-Query -EmployeeId '00123' -ExpectedAmounts @($firstAmount, $secondAmount)
    Assert-Query -EmployeeId '123' -ExpectedAmounts @('99.00')
    if (@(Get-Content -LiteralPath $records).Count -ne 3) {
        throw 'Expected three physical JSONL records'
    }

    $malformedRows = @(
        "`n",
        '{"EmployeeId":"00123","Amount":"0008.50"}',
        "{`"EmployeeId`":`"00123`"}`n",
        "{`"EmployeeId`":`"00123`",`"Amount`":null}`n",
        "{`"EmployeeId`":`"00123`",`"EmployeeId`":`"123`",`"Amount`":`"0008.50`"}`n"
    )
    foreach ($row in $malformedRows) {
        [IO.File]::WriteAllText($records, $row)
        $hash = (Get-FileHash -LiteralPath $records).Hash
        $output = @(Invoke-Fixture -Operation @('--query-record', '00123') -ExpectedExit 1)
        if ($output.Count -ne 0) {
            throw 'Malformed store returned query evidence'
        }
        $null = Invoke-Fixture -Operation @('--save-record', '00123', $firstAmount) -ExpectedExit 1
        if ((Get-FileHash -LiteralPath $records).Hash -ne $hash) {
            throw 'Save modified a malformed store'
        }
    }

    Write-Output 'PASS WinForms fixture headless smoke'
}
finally {
    if (Test-Path -LiteralPath $store) {
        Remove-Item -LiteralPath $store -Recurse -Force
    }
}
