choco pack
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

choco push zar-rs.0.18.0.nupkg --source https://push.chocolatey.org/
exit $LASTEXITCODE