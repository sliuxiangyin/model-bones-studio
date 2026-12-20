# Windows PowerShell 5.1. Run serially, never launch the GUI or write model sidecars.
param([ValidateRange(3,21)][int]$Runs=5,[string]$Name=('p0-' + (Get-Date -Format 'yyyyMMdd-HHmmss')))
$ErrorActionPreference='Stop'
if ($Name -notmatch '^[a-zA-Z0-9_-]+$') { throw 'Invalid sample name' }
Push-Location (Join-Path $PSScriptRoot '..')
$previousEncoding=[Console]::OutputEncoding
try {
    [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
    $dir=Join-Path (Get-Location) ('artifacts/'+$Name)
    if(Test-Path -LiteralPath $dir){throw "Refusing to overwrite $dir"}
    $build=cargo build --release --locked -p model-core --bin p0_baseline --message-format=json-render-diagnostics
    if ($LASTEXITCODE -ne 0){throw 'Release build failed'}
    $exe=($build | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.target.name -eq 'p0_baseline' -and $_.executable } | Select-Object -Last 1).executable
    if (!$exe) {throw 'Cargo did not report a binary'}
    $names=@('nren-12_preview','role-1_export')
    function Inputs {
        foreach($stem in $names){
            foreach($suffix in '.glb','.body-landmarks.json','.part-classification.json','_hand_joints.json','_faceit_landmarks.json'){
                $file="../../assets/characters/$stem$suffix"
                $hash=if(Test-Path -LiteralPath $file){(Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash}else{'absent'}
                "$stem$suffix $hash"
            }
        }
    }
    $before=@(Inputs)
    $rev=git rev-parse HEAD
    if($LASTEXITCODE -ne 0){throw 'Git revision unavailable'}
    $meta=[ordered]@{schema=1;started=(Get-Date -Format o);revision=$rev;binary_sha256=(Get-FileHash $exe).Hash;rustc=(rustc -V);cpu=(Get-ItemProperty 'HKLM:/HARDWARE/DESCRIPTION/System/CentralProcessor/0').ProcessorNameString;threads=$env:NUMBER_OF_PROCESSORS;profile='release';runs=$Runs;input_sha256=$before}
    $samples=@()
    foreach($i in 0..$Runs){
        foreach($stem in $names){
            $raw=& $exe "../../assets/characters/$stem.glb"
            if ($LASTEXITCODE -ne 0){throw "Probe failed: $stem round $i"}
            $row=$raw | ConvertFrom-Json
            if($row.model -ne "$stem.glb" -or $row.actions.Count -lt 13 -or $row.bytes.loaded.peak_resident -le 0){throw "Incomplete $stem"}
            Write-Host "round=$i $stem load_ms=$($row.timing_ms.load)"
            if($i -gt 0){$samples+=$raw}
        }
    }
    if(Compare-Object $before @(Inputs)){throw 'Model inputs changed during benchmark'}
    $json='{"meta":'+($meta | ConvertTo-Json -Depth 4 -Compress)+',"samples":['+($samples -join ",`n")+']}'
    New-Item -ItemType Directory -Path $dir -ErrorAction Stop | Out-Null
    [IO.File]::WriteAllText((Join-Path $dir 'samples.json'),$json,[Text.UTF8Encoding]::new($false))
    Write-Host "Wrote $dir/samples.json"
} finally {
    [Console]::OutputEncoding=$previousEncoding
    Pop-Location
}
