# Sets up what OpenSSL's build needs on CI's and the release's windows-latest runners (#1520):
# libssh2 is built against a vendored OpenSSL there too (`openssl-src`, through openssl-sys).
#
# - NASM, for OpenSSL's assembly (AES-NI and other fast, constant-time code). The runner image
#   has none; it comes from Chocolatey, at a pinned version, with retries. Its folder goes on
#   PATH, and OPENSSL_RUST_USE_NASM=1 makes a build without it fail instead of quietly leaving
#   the assembly out.
# - A native Windows Perl for OpenSSL's Configure: the image's Strawberry Perl. Git for Windows'
#   Perl, first on PATH in `shell: bash` steps, fails there, so OPENSSL_SRC_PERL names
#   Strawberry's perl.exe for every later step.
#
# Both variables go to GITHUB_ENV, the NASM folder to GITHUB_PATH.
$ErrorActionPreference = 'Stop'

$nasmVersion = '2.16.3'
$attempts = 3
for ($attempt = 1; ; $attempt++) {
    choco install nasm --version $nasmVersion --no-progress -y
    if ($LASTEXITCODE -eq 0) { break }
    if ($attempt -ge $attempts) { throw "choco install nasm failed $attempts times ($LASTEXITCODE)" }
    Write-Host "choco install nasm failed ($LASTEXITCODE); retrying in 15 s"
    Start-Sleep -Seconds 15
}
$nasmDir = Join-Path $env:ProgramFiles 'NASM'
& (Join-Path $nasmDir 'nasm.exe') -v
if ($LASTEXITCODE -ne 0) { throw "nasm.exe in $nasmDir doesn't run" }

$perl = 'C:\Strawberry\perl\bin\perl.exe'
$perlOs = & $perl -e 'print $^O'
if ($LASTEXITCODE -ne 0 -or $perlOs -ne 'MSWin32') {
    throw "$perl is not a native Windows Perl ($perlOs)"
}
& $perl -v | Select-Object -First 2 | Out-Host

Add-Content -Path $env:GITHUB_PATH -Value $nasmDir
Add-Content -Path $env:GITHUB_ENV -Value "OPENSSL_SRC_PERL=$perl"
Add-Content -Path $env:GITHUB_ENV -Value 'OPENSSL_RUST_USE_NASM=1'
