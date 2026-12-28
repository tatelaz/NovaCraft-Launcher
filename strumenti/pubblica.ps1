# Pubblica una nuova versione di NovaCraft: chi ha gia' il launcher si aggiorna da solo.
# Si avvia con un doppio clic su "pubblica-aggiornamento.bat".
param([string]$Versione, [string]$Novita, [switch]$SoloProva)
$ErrorActionPreference = 'Stop'
$Repo = 'tatelaz/NovaCraft-Launcher'
$Chiave = Join-Path $env:USERPROFILE '.tauri\novacraft.key'
Set-Location (Split-Path $PSScriptRoot -Parent)

function Basta($testo) { Write-Host "`n[ERRORE] $testo" -ForegroundColor Red; exit 1 }
function Scrivi($file, $testo) { [IO.File]::WriteAllText((Join-Path (Get-Location) $file), $testo, (New-Object Text.UTF8Encoding $false)) }
function Leggi($file) { [IO.File]::ReadAllText((Join-Path (Get-Location) $file)) }

if (-not (Test-Path $Chiave)) { Basta "Manca la chiave di firma ($Chiave). Senza quella i launcher installati rifiutano l'aggiornamento." }
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { Basta 'Manca GitHub CLI: installalo da https://cli.github.com e fai "gh auth login".' }
# In PowerShell un programma che scrive un avviso fa fermare tutto: qui conta solo l'esito.
function Esito([scriptblock]$comando) {
  $prima = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
  try { $testo = & $comando 2>$null } finally { $ErrorActionPreference = $prima }
  return $testo
}
[void](Esito { gh auth status })
if ($LASTEXITCODE -ne 0) { Basta 'Non sei collegato a GitHub: apri un terminale e scrivi "gh auth login".' }

# 1. Numero di versione
$conf = Leggi 'src-tauri\tauri.conf.json'
$attuale = [regex]::Match($conf, '"version":\s*"([^"]+)"').Groups[1].Value
$uscita = Esito { gh release view --repo $Repo --json tagName --jq .tagName }
Write-Host "Versione nel progetto: $attuale    Ultima pubblicata: $(if ($uscita) { $uscita } else { 'nessuna' })"
if (-not $Versione) {
  $v = [version]$attuale
  $proposta = if ($uscita -eq "v$attuale") { "$($v.Major).$($v.Minor).$($v.Build + 1)" } else { $attuale }
  $Versione = Read-Host "Numero della nuova versione [$proposta]"
  if (-not $Versione) { $Versione = $proposta }
}
if ($Versione -notmatch '^\d+\.\d+\.\d+$') { Basta 'La versione deve essere tipo 1.2.0' }
if (-not $SoloProva -and $uscita -and ([version]$Versione -le [version]$uscita.TrimStart('v'))) { Basta "La $Versione non e' piu' nuova della $uscita gia' pubblicata: i launcher non la vedrebbero." }

# 2. Novita' da raccontare
if (-not $Novita) {
  Write-Host "`nScrivi le novita', una per riga. Riga vuota per finire:"
  $righe = @()
  while ($r = Read-Host '-') { $righe += "- $r" }
  $Novita = $righe -join "`n"
}

# 3. Compila e firma
Scrivi 'src-tauri\tauri.conf.json' ($conf -replace '("version":\s*")[^"]+', "`${1}$Versione")
Scrivi 'package.json' ((Leggi 'package.json') -replace '("version":\s*")[^"]+', "`${1}$Versione")
Scrivi 'src-tauri\Cargo.toml' ([regex]::new('(?m)^version = "[^"]+"').Replace((Leggi 'src-tauri\Cargo.toml'), "version = `"$Versione`"", 1))
Write-Host "`nCompilo la $Versione (qualche minuto)..."
# I messaggi di avanzamento passano da "errore": non devono fermare lo script.
$ErrorActionPreference = 'Continue'
npm run tauri build -- --bundles nsis
$esito = $LASTEXITCODE
$ErrorActionPreference = 'Stop'
if ($esito -ne 0) { Basta 'La compilazione non e'' riuscita: non ho pubblicato niente.' }

$setup = Get-ChildItem "src-tauri\target\release\bundle\nsis\*_${Versione}_x64-setup.exe" | Select-Object -First 1
if (-not $setup) { Basta 'Installer non trovato.' }

# La firma: i launcher installati accettano solo file firmati con questa chiave.
Remove-Item "$($setup.FullName).sig" -ErrorAction SilentlyContinue
$ErrorActionPreference = 'Continue'
node node_modules\@tauri-apps\cli\tauri.js signer sign --private-key-path $Chiave --password= $setup.FullName | Out-Null
$ErrorActionPreference = 'Stop'
if (-not (Test-Path "$($setup.FullName).sig")) { Basta 'La firma non e'' riuscita: non ho pubblicato niente.' }

# 4. File da pubblicare: l'installer e la "carta d'identita'" della versione
$out = 'NovaCraft-Release'
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item $setup.FullName "$out\NovaCraft-Launcher-Setup.exe" -Force
Copy-Item 'src-tauri\target\release\novacraft-launcher.exe' "$out\NovaCraft-Launcher.exe" -Force
$latest = [ordered]@{
  version = $Versione
  notes = $Novita
  pub_date = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
  platforms = @{ 'windows-x86_64' = @{
    signature = [IO.File]::ReadAllText("$($setup.FullName).sig")
    url = "https://github.com/$Repo/releases/download/v$Versione/NovaCraft-Launcher-Setup.exe"
  } }
}
Scrivi "$out\latest.json" ($latest | ConvertTo-Json -Depth 5)
Scrivi "$out\novita.md" $Novita

if ($SoloProva) { Write-Host "`nProva finita: i file sono in $out, non ho pubblicato niente." -ForegroundColor Green; exit 0 }
Write-Host "`nTutto pronto. Se confermi, la $Versione arriva a chiunque abbia il launcher." -ForegroundColor Yellow
if ((Read-Host 'Pubblico? (s/n)') -notmatch '^[sS]') { Write-Host 'Ok, non pubblico. I file restano in NovaCraft-Release.'; exit 0 }
$ErrorActionPreference = 'Continue'
gh release create "v$Versione" "$out\NovaCraft-Launcher-Setup.exe" "$out\latest.json" --repo $Repo --title "NovaCraft $Versione" --notes-file "$out\novita.md" --latest
if ($LASTEXITCODE -ne 0) { Basta 'GitHub non ha accettato la pubblicazione.' }
Write-Host "`nFatto! Chi ha il launcher si aggiorna da solo alla prossima apertura." -ForegroundColor Green
Write-Host "Link da dare agli amici: https://github.com/$Repo/releases/latest/download/NovaCraft-Launcher-Setup.exe"
