# Build only with the local user's prepared shader variants.
[CmdletBinding()]
param([switch]$RefreshShaders)
$ErrorActionPreference = 'Stop'
$previous = @{}
foreach ($key in 'CAERASCAPE_DX_PACK','CAERASCAPE_FRAME_CACHE','CAERASCAPE_EXPORT_GLSL','CAERASCAPE_AUDIT_ID','CAERASCAPE_SOAK') {
    $previous[$key] = [Environment]::GetEnvironmentVariable($key)
}
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $env:CAERASCAPE_FRAME_CACHE = '1'
    $env:CAERASCAPE_AUDIT_ID = $null
    $env:CAERASCAPE_SOAK = $null
    if ($RefreshShaders) {
        $env:CAERASCAPE_DX_PACK = $null
        $env:CAERASCAPE_EXPORT_GLSL = (New-Item -ItemType Directory -Force target/dxsrc).FullName
        cargo test --release --locked -- --ignored --test-threads=1 native::frames native::shaders lighting_passes collection_lighting new_action_pages
        if ($LASTEXITCODE) { throw 'Collection shader export failed' }
        python tools/dx11.py
        if ($LASTEXITCODE) { throw 'Shader conversion failed' }
    }
    $env:CAERASCAPE_EXPORT_GLSL = $null
    if (!(Test-Path 'target/dx11/*.bin')) { throw 'Run with -RefreshShaders to prepare the local pack.' }
    $env:CAERASCAPE_DX_PACK = (Resolve-Path target/dx11).Path
    cargo test --release --locked -- --ignored --test-threads=1 d3d_collection sprite_pixels new_sticker_controls new_action_pages
    if ($LASTEXITCODE) { throw 'Direct3D validation failed' }
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Release build failed' }
} finally {
    Pop-Location
    foreach ($key in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($key,$previous[$key])
    }
}
