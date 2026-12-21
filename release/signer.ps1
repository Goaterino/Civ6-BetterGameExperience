<#
.SYNOPSIS
Signe une release en brouillon de BetterGameExperience (Authenticode), puis refait son manifeste.
Voir release/README.md, « Signature Authenticode ».

.DESCRIPTION
Le workflow de release compile sur GitHub et crée un brouillon « (à signer) ». La clé du
certificat de signature de code est dans un coffre distant, ouvert par une application de bureau
avec un code à usage unique : elle ne peut pas servir dans la CI. Ce script, lancé depuis le PC qui
a accès au certificat :
  1. télécharge les fichiers du brouillon et vérifie le manifeste tel que la CI l'a signé ;
  2. signe les deux DLL et l'installeur (signtool, SHA-256, horodatage RFC 3161), sorti de son zip
     BetterGameExperience_V<version>_Windows.zip, puis refait ce zip et remplace l'exe livré seul
     à côté (BetterGameExperience_V<version>.exe), s'il y en a un. Un installeur identique, hors
     signature, à celui de la dernière release publiée n'est pas re-signé : sa copie signée est
     reprise telle quelle, pour garder le même hash (updater/README.md, « Hash stable ») ;
  3. recalcule le manifeste (taille et SHA-256 changent avec la signature) et le re-signe en ed25519 ;
  4. renvoie le tout dans le brouillon et retire « (à signer) » du titre.
Le brouillon reste à relire et publier à la main.

Rien de personnel dans ce fichier. Le certificat est choisi par son empreinte : -Empreinte, sinon
$env:BGE_EMPREINTE_SIGNATURE, sinon %USERPROFILE%\.bgd\empreinte_signature.txt, sinon le seul
certificat de signature de code (avec sa clé) du magasin de l'utilisateur. La clé ed25519 du
manifeste vient de $env:BGD_SIGNING_KEY, sinon de %USERPROFILE%\.bgd\signing_key.txt.

Relancer le script sur un brouillon déjà signé ne re-signe pas les fichiers qui portent déjà une
signature valide du même certificat.

.EXAMPLE
.\release\signer.ps1 v0.12.0
.\release\signer.ps1 -Dossier C:\chemin\vers\artefact      (signe un dossier local, sans GitHub)
#>
[CmdletBinding(DefaultParameterSetName = 'Release')]
param(
	[Parameter(ParameterSetName = 'Release', Position = 0, Mandatory = $true)][string]$Tag,
	[Parameter(ParameterSetName = 'Dossier', Mandatory = $true)][string]$Dossier,
	[string]$Empreinte,
	[string]$Horodatage = 'http://time.certum.pl'
)

$ErrorActionPreference = 'Stop'
try { [Console]::OutputEncoding = [Text.Encoding]::UTF8 } catch {}

$ici = $PSScriptRoot
$manifestPy = Join-Path $ici 'manifest.py'
$dossierBgd = Join-Path $env:USERPROFILE '.bgd'
$suffixeBrouillon = ' (à signer)'
$description = 'BetterGameExperience'

function Stop-Signature([string]$message) {
	Write-Host $message -ForegroundColor Red
	exit 1
}

function Invoke-Natif {
	# Lance un exécutable et s'arrête s'il échoue (PowerShell 5.1 ne le fait pas seul).
	param([string]$Exe, [string[]]$Arguments)
	& $Exe @Arguments
	if ($LASTEXITCODE -ne 0) { Stop-Signature "Échec : $Exe $($Arguments -join ' ')" }
}

function Find-Signtool {
	$cmd = Get-Command signtool.exe -ErrorAction SilentlyContinue
	if ($cmd) { return $cmd.Source }
	$kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
	$trouve = Get-ChildItem $kits -Directory -ErrorAction SilentlyContinue |
		Where-Object { $_.Name -match '^\d+(\.\d+)+$' } |
		Sort-Object { [version]$_.Name } -Descending |
		ForEach-Object { Join-Path $_.FullName 'x64\signtool.exe' } |
		Where-Object { Test-Path $_ } |
		Select-Object -First 1
	if (-not $trouve) {
		Stop-Signature 'signtool introuvable : installer le Windows SDK (« Signing Tools for Desktop Apps » suffit).'
	}
	return $trouve
}

function Get-Certificat {
	$e = $Empreinte
	if (-not $e) { $e = $env:BGE_EMPREINTE_SIGNATURE }
	$fichier = Join-Path $dossierBgd 'empreinte_signature.txt'
	if (-not $e -and (Test-Path $fichier)) { $e = (Get-Content $fichier -Raw).Trim() }
	if ($e) {
		$e = ($e -replace '\s', '').ToUpperInvariant()
		$c = Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.Thumbprint -eq $e }
		if (-not $c) { Stop-Signature "Certificat $e absent du magasin de l'utilisateur : l'application du coffre est-elle connectée ?" }
	} else {
		$c = @(Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date) })
		if ($c.Count -eq 0) { Stop-Signature "Aucun certificat de signature de code avec sa clé : l'application du coffre est-elle connectée ?" }
		if ($c.Count -gt 1) {
			$c | ForEach-Object { Write-Host "  $($_.Thumbprint)  $($_.Subject)" }
			Stop-Signature "Plusieurs certificats possibles : en choisir un avec -Empreinte ou $fichier."
		}
		$c = $c[0]
	}
	if (-not $c.HasPrivateKey) { Stop-Signature "Le certificat $($c.Thumbprint) n'est relié à aucune clé." }
	if ($c.NotAfter -le (Get-Date)) { Stop-Signature "Le certificat $($c.Thumbprint) a expiré le $($c.NotAfter)." }
	return $c
}

function Get-CleManifeste {
	if ($env:BGD_SIGNING_KEY) { return $env:BGD_SIGNING_KEY }
	$fichier = Join-Path $dossierBgd 'signing_key.txt'
	if (-not (Test-Path $fichier)) { Stop-Signature "Clé du manifeste absente : ni BGD_SIGNING_KEY ni $fichier." }
	return (Get-Content $fichier -Raw).Trim()
}

function Test-SigneePar([string]$Chemin, $Certificat) {
	$s = Get-AuthenticodeSignature $Chemin
	return ($s.Status -eq 'Valid' -and $s.SignerCertificate.Thumbprint -eq $Certificat.Thumbprint)
}

function Invoke-Signature([string]$Signtool, [string]$Chemin, $Certificat) {
	if (Test-SigneePar $Chemin $Certificat) {
		Write-Host "Déjà signé : $(Split-Path $Chemin -Leaf)"
		return
	}
	# Le serveur d'horodatage refuse parfois une requête : quelques essais avant d'abandonner.
	for ($essai = 1; $essai -le 4; $essai++) {
		& $Signtool sign /sha1 $Certificat.Thumbprint /s My /fd sha256 /tr $Horodatage /td sha256 /d $description /du "https://github.com/$depot" $Chemin
		if ($LASTEXITCODE -eq 0) { break }
		if ($essai -eq 4) { Stop-Signature "Échec de la signature : $Chemin" }
		Write-Host "Nouvel essai dans $(5 * $essai) s..." -ForegroundColor Yellow
		Start-Sleep -Seconds (5 * $essai)
	}
	Invoke-Natif $Signtool @('verify', '/pa', '/q', $Chemin)
	if (-not (Test-SigneePar $Chemin $Certificat)) { Stop-Signature "Signature invalide après coup : $Chemin" }
	Write-Host "Signé : $(Split-Path $Chemin -Leaf)" -ForegroundColor Green
}

function Get-EmpreinteHorsSignature([string]$Chemin) {
	# SHA-256 d'un exe sans sa signature Authenticode : tout le fichier, sauf le champ CheckSum de
	# l'en-tête optionnel, l'entrée « Security » du répertoire de données et la table des certificats
	# (en fin de fichier, alignée sur 8 octets, ce que signtool fait en complétant de zéros). Un exe
	# non signé et sa copie signée ont la même empreinte.
	$o = [IO.File]::ReadAllBytes($Chemin)
	$pe = [BitConverter]::ToInt32($o, 0x3c)
	if ([BitConverter]::ToUInt32($o, $pe) -ne 0x4550) { Stop-Signature "Pas un exe PE : $Chemin" }
	$opt = $pe + 24
	$repertoire = if ([BitConverter]::ToUInt16($o, $opt) -eq 0x20b) { $opt + 112 } else { $opt + 96 }
	$checksum = $opt + 64
	$securite = $repertoire + 4 * 8
	$debutCertificats = [BitConverter]::ToUInt32($o, $securite)
	$tailleCertificats = [BitConverter]::ToUInt32($o, $securite + 4)
	$fin = if ($tailleCertificats -gt 0) { [int]$debutCertificats } else { $o.Length }
	$sha = [Security.Cryptography.SHA256]::Create()
	[void]$sha.TransformBlock($o, 0, $checksum, $null, 0)
	[void]$sha.TransformBlock($o, $checksum + 4, $securite - $checksum - 4, $null, 0)
	[void]$sha.TransformBlock($o, $securite + 8, $fin - $securite - 8, $null, 0)
	$bourrage = (8 - $fin % 8) % 8
	if ($tailleCertificats -eq 0 -and $bourrage -gt 0) {
		[void]$sha.TransformBlock((New-Object byte[] $bourrage), 0, $bourrage, $null, 0)
	}
	[void]$sha.TransformFinalBlock((New-Object byte[] 0), 0, 0)
	return [BitConverter]::ToString($sha.Hash) -replace '-', ''
}

function Use-InstalleurPrecedent([string]$Installeur, $Certificat) {
	# Hash stable (updater/README.md, « Hash stable ») : si l'installeur compilé est celui de la
	# dernière release publiée, au même code près, on reprend la copie déjà signée, octet pour octet.
	# Une nouvelle signature (son horodatage) changerait le hash, et la réputation acquise auprès des
	# antivirus repartirait de zéro.
	$publiees = gh release list --repo $depot --exclude-drafts --limit 10 --json tagName | ConvertFrom-Json
	if ($LASTEXITCODE -ne 0) { Stop-Signature 'Liste des releases illisible (gh release list).' }
	$precedente = @($publiees | Where-Object { $_.tagName -ne $Tag } | Select-Object -First 1)
	if ($precedente.Count -eq 0) { Write-Host 'Aucune release publiée : installeur signé à neuf.'; return }
	$tagPrecedent = $precedente[0].tagName
	$dossier = Join-Path ([IO.Path]::GetTempPath()) "bge_signature_precedent_$([guid]::NewGuid().ToString('N'))"
	New-Item -ItemType Directory $dossier | Out-Null
	try {
		gh release download $tagPrecedent --repo $depot --dir $dossier --pattern 'BetterGameExperience_V*.exe' 2>$null
		$ancien = @(Get-ChildItem $dossier -Filter '*.exe' | Select-Object -First 1)
		if ($LASTEXITCODE -ne 0 -or $ancien.Count -eq 0) {
			Write-Host "Pas d'installeur seul dans $tagPrecedent : installeur signé à neuf."
			return
		}
		$ancien = $ancien[0].FullName
		if (-not (Test-SigneePar $ancien $Certificat)) {
			Write-Host "L'installeur de $tagPrecedent n'est pas signé par ce certificat : installeur signé à neuf."
			return
		}
		if ((Get-EmpreinteHorsSignature $ancien) -ne (Get-EmpreinteHorsSignature $Installeur)) {
			Write-Host "Installeur changé depuis $tagPrecedent : signé à neuf." -ForegroundColor Yellow
			return
		}
		Copy-Item -LiteralPath $ancien -Destination $Installeur -Force
		Write-Host "Installeur identique à celui de $tagPrecedent : sa copie signée est reprise (même hash)." -ForegroundColor Green
	} finally {
		Remove-Item $dossier -Recurse -Force
	}
}

# --- Prérequis, avant de toucher à quoi que ce soit ---
$signtool = Find-Signtool
$certificat = Get-Certificat
$cle = Get-CleManifeste
# Dépôt GitHub : celui du remote de ce clone (aussi l'adresse affichée dans la signature).
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { Stop-Signature 'gh (GitHub CLI) introuvable.' }
Push-Location $ici
try { $depot = gh repo view --json nameWithOwner -q .nameWithOwner } finally { Pop-Location }
if ($LASTEXITCODE -ne 0 -or -not $depot) { Stop-Signature 'Dépôt GitHub introuvable (gh repo view).' }
$python = (Get-Command python -ErrorAction SilentlyContinue).Source
if (-not $python) { Stop-Signature 'python introuvable.' }
& $python -c 'import cryptography' 2>$null
if ($LASTEXITCODE -ne 0) { Stop-Signature 'Module Python cryptography absent : pip install cryptography' }
Write-Host "Certificat : $($certificat.Subject) (expire le $($certificat.NotAfter.ToString('d')))"

# --- Fichiers à signer ---
if ($PSCmdlet.ParameterSetName -eq 'Release') {
	$infos = gh release view $Tag --repo $depot --json isDraft,name | ConvertFrom-Json
	if ($LASTEXITCODE -ne 0) { Stop-Signature "Release $Tag introuvable." }
	# Une release publiée est déjà chez les joueurs : changer ses fichiers changerait leurs SHA-256.
	if (-not $infos.isDraft) { Stop-Signature "$Tag est déjà publiée : on ne signe qu'un brouillon." }
	$dist = Join-Path ([IO.Path]::GetTempPath()) "bge_signature_$Tag"
	if (Test-Path $dist) { Remove-Item $dist -Recurse -Force }
	New-Item -ItemType Directory $dist | Out-Null
	Invoke-Natif gh @('release', 'download', $Tag, '--repo', $depot, '--dir', $dist)
} else {
	$dist = (Resolve-Path $Dossier).Path
}

$manifeste = Join-Path $dist 'manifest.json'
foreach ($f in @($manifeste, "$manifeste.sig")) {
	if (-not (Test-Path $f)) { Stop-Signature "Fichier absent : $f" }
}
$dlls = @('BGD_GameCore_XP2.dll', 'winmm.dll') | ForEach-Object { Join-Path $dist $_ }
foreach ($f in $dlls) { if (-not (Test-Path $f)) { Stop-Signature "Fichier absent : $f" } }

# L'installeur est livré dans un zip qui ne contient que lui (les navigateurs bloquent plus volontiers
# un .exe nu) : il est sorti du zip pour être signé, puis le zip est refait.
$zips = @(Get-ChildItem $dist -Filter 'BetterGameExperience_V*_Windows.zip' | ForEach-Object { $_.FullName })
if ($zips.Count -ne 1) { Stop-Signature "Il faut exactement un BetterGameExperience_V*_Windows.zip dans $dist." }
$zip = $zips[0]
$nomExe = (Split-Path $zip -Leaf) -replace '_Windows\.zip$', '.exe'
$dossierZip = Join-Path ([IO.Path]::GetTempPath()) "bge_signature_zip_$([guid]::NewGuid().ToString('N'))"
Expand-Archive -LiteralPath $zip -DestinationPath $dossierZip
$contenu = @(Get-ChildItem $dossierZip -Recurse -File)
if ($contenu.Count -ne 1 -or $contenu[0].Name -ne $nomExe -or $contenu[0].DirectoryName -ne $dossierZip) {
	Remove-Item $dossierZip -Recurse -Force
	Stop-Signature "$(Split-Path $zip -Leaf) doit contenir $nomExe et rien d'autre."
}
$installeurs = @($contenu[0].FullName)
# Le même installeur est aussi livré seul à côté du zip (absent des brouillons d'avant la 0.16.0) :
# il doit être identique à celui du zip, puis il est remplacé par la copie signée.
$exeSeul = Join-Path $dist $nomExe
$avecExeSeul = Test-Path $exeSeul
if ($avecExeSeul -and (Get-FileHash $exeSeul).Hash -ne (Get-FileHash $installeurs[0]).Hash) {
	Remove-Item $dossierZip -Recurse -Force
	Stop-Signature "$nomExe diffère de celui du zip : rien n'est signé."
}

# Le manifeste reçu doit être celui de la CI, intact, avant qu'on le refasse : sinon on signerait des
# fichiers qui ne sont pas ceux du workflow. Sauf si ce brouillon a déjà été signé par ce script.
$dejaSignes = @($dlls | Where-Object { Test-SigneePar $_ $certificat }).Count -eq $dlls.Count
Write-Host 'Vérification du manifeste reçu...'
& $python -I $manifestPy verify $manifeste
if ($LASTEXITCODE -ne 0 -and -not $dejaSignes) { Stop-Signature 'Le manifeste reçu ne correspond pas aux fichiers : rien n''est signé.' }

# --- Signature Authenticode ---
if ($PSCmdlet.ParameterSetName -eq 'Release') { Use-InstalleurPrecedent $installeurs[0] $certificat }
foreach ($f in $dlls + $installeurs) { Invoke-Signature $signtool $f $certificat }
Remove-Item $zip -Force
Compress-Archive -LiteralPath $installeurs[0] -DestinationPath $zip
if ($avecExeSeul) { Copy-Item -LiteralPath $installeurs[0] -Destination $exeSeul -Force }
Remove-Item $dossierZip -Recurse -Force
Write-Host "Zip refait : $(Split-Path $zip -Leaf)" -ForegroundColor Green
if ($avecExeSeul) {
	if (-not (Test-SigneePar $exeSeul $certificat)) { Stop-Signature "Signature invalide : $exeSeul" }
	Write-Host "Installeur seul remplacé : $nomExe" -ForegroundColor Green
}

# --- Manifeste refait et re-signé ---
& $python -I $manifestPy rehash $manifeste | Out-Null
if ($LASTEXITCODE -ne 0) { Stop-Signature 'Échec du recalcul du manifeste.' }
$ancienneCle = $env:BGD_SIGNING_KEY
try {
	$env:BGD_SIGNING_KEY = $cle
	Invoke-Natif $python @('-I', $manifestPy, 'sign', $manifeste)
} finally {
	$env:BGD_SIGNING_KEY = $ancienneCle
}
Invoke-Natif $python @('-I', $manifestPy, 'verify', $manifeste)

# --- Retour dans le brouillon ---
if ($PSCmdlet.ParameterSetName -eq 'Release') {
	$envoi = @($dlls + @($zip, $manifeste, "$manifeste.sig"))
	if ($avecExeSeul) { $envoi += $exeSeul }
	Invoke-Natif gh (@('release', 'upload', $Tag, '--repo', $depot, '--clobber') + $envoi)
	if ($infos.name.EndsWith($suffixeBrouillon)) {
		$titre = $infos.name.Substring(0, $infos.name.Length - $suffixeBrouillon.Length)
		Invoke-Natif gh @('release', 'edit', $Tag, '--repo', $depot, '--title', $titre)
	}
	Remove-Item $dist -Recurse -Force
	Write-Host "Brouillon $Tag signé. Il reste à le relire et le publier sur GitHub." -ForegroundColor Green
} else {
	Write-Host "Dossier signé : $dist" -ForegroundColor Green
}
