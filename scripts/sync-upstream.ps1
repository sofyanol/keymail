# Safely syncs upstream flectar/mail updates into this KeyMail fork
# and verifies the isolated otp-capture crate tests still pass.

$ErrorActionPreference = "Stop"

Write-Host "Fetching latest upstream/main from flectar/mail..." -ForegroundColor Cyan
git fetch upstream main

Write-Host "Merging upstream/main into current branch..." -ForegroundColor Cyan
git merge upstream/main

if ($LASTEXITCODE -ne 0) {
    Write-Host "Merge conflicts detected. Resolve them cleanly (otp-capture is isolated in crates/otp-capture/)." -ForegroundColor Yellow
    exit $LASTEXITCODE
}

Write-Host "Running otp-capture crate tests..." -ForegroundColor Cyan
cargo test -p otp-capture

Write-Host "Sync complete! All otp-capture tests passed." -ForegroundColor Green
