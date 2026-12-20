param(
 [Parameter(Mandatory)][string]$Portable,
 [Parameter(Mandatory)][uri]$BaseUrl,
 [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$Thumbprint
)
$ErrorActionPreference = 'Stop'
if ($BaseUrl.Scheme -ne 'https' -or $BaseUrl.Query -or $BaseUrl.Fragment -or $BaseUrl.UserInfo) { throw 'Use an HTTPS directory URL' }
$base = [Security.SecurityElement]::Escape($BaseUrl.AbsoluteUri.TrimEnd('/'))
$cert = Get-Item "Cert:\CurrentUser\My\$Thumbprint"
if (!$cert.HasPrivateKey) { throw 'Signing key unavailable' }
$publisher = [Security.SecurityElement]::Escape($cert.Subject)
$version = (Get-Item "$Portable\vertune.exe").VersionInfo.FileVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Expected a three-part file version' }
$v = "$version.0"
$out = (New-Item -ItemType Directory -Path "$PSScriptRoot\dist-$version").FullName
$stage = (New-Item -ItemType Directory -Path "$out\package").FullName
foreach ($item in 'vertune.exe','WebView2Loader.dll','licenses') { Copy-Item "$Portable\$item" $stage -Recurse }
Copy-Item "$PSScriptRoot\Assets" $stage -Recurse
@"
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap rescap">
<Identity Name="Vertune.Browser" Publisher="$publisher" Version="$v" ProcessorArchitecture="x64"/>
<Properties><DisplayName>Vertune</DisplayName><PublisherDisplayName>Vertune</PublisherDisplayName><Logo>Assets\logo50.png</Logo></Properties>
<Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.22621.0"/></Dependencies>
<Resources><Resource Language="ru-RU"/></Resources>
<Applications><Application Id="Vertune" Executable="vertune.exe" EntryPoint="Windows.FullTrustApplication">
<uap:VisualElements DisplayName="Vertune" Description="Vertune Browser" BackgroundColor="#212121" Square150x150Logo="Assets\logo150.png" Square44x44Logo="Assets\logo44.png"/>
</Application></Applications>
<Capabilities><rescap:Capability Name="runFullTrust"/></Capabilities></Package>
"@ | Set-Content "$stage\AppxManifest.xml" -Encoding UTF8
$file = "Vertune-$version.msix"
makeappx.exe pack /d $stage /p "$out\$file"
if ($LASTEXITCODE) { throw 'Packaging failed' }
signtool.exe sign /fd SHA256 /sha1 $Thumbprint "$out\$file"
if ($LASTEXITCODE) { throw 'Signing failed' }
signtool.exe verify /pa "$out\$file"
if ($LASTEXITCODE) { throw 'Verification failed' }
@"
<AppInstaller xmlns="http://schemas.microsoft.com/appx/appinstaller/2018" Version="$v" Uri="$base/Vertune.appinstaller">
<MainPackage Name="Vertune.Browser" Publisher="$publisher" Version="$v" ProcessorArchitecture="x64" Uri="$base/$file"/>
<UpdateSettings><OnLaunch HoursBetweenUpdateChecks="12"/><AutomaticBackgroundTask/></UpdateSettings>
</AppInstaller>
"@ | Set-Content "$out\Vertune.appinstaller" -Encoding UTF8
