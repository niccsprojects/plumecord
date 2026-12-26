& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'

    $releases = 'https://github.com/niccsprojects/plumecord/releases'
    $keys = @(
        'RWSlMOtKo1MPX1w4ApCv6x0M79yMPFM/i+z0xmrqU4wvlVNX2d9qUpZ8'
        'RWSzarVD0KfhqWJwAPo2/gpEIwo/pvSPLK1u8VHYguDA22yalB1fZdJP'
        'RWTcGIMkFwzlyZJKsv+2RUvj3l0pybfFTZLVBjnj+4TypZMYZ5C7Bbjv'
    )
    if ($env:PLUMECORD_RELEASES) { $releases = $env:PLUMECORD_RELEASES.TrimEnd('/') }
    $checkOnly = $env:PLUMECORD_CHECK_ONLY -eq '1'
    if ($ExecutionContext.SessionState.LanguageMode -ne 'FullLanguage') {
        Write-Host 'This PC only allows limited scripts. Download the setup with your browser instead.' -ForegroundColor Red
        Write-Host 'The setup is here: https://github.com/niccsprojects/plumecord/releases/latest'
        if ($checkOnly) { throw 'the check failed' }
        return
    }

    function Stop-Install([string] $text) {
        $stop = New-Object System.Exception $text
        $stop.Data['plumecord'] = $true
        throw $stop
    }

    function Get-Asset([string] $from, [string] $name, [string] $folder) {
        $to = Join-Path $folder $name
        try {
            Invoke-WebRequest -Uri "$releases/$from/$name" -OutFile $to -UseBasicParsing -TimeoutSec 600
        } catch {
            $status = 0
            if ($_.Exception.PSObject.Properties['Response'] -and $_.Exception.Response) {
                $status = [int] $_.Exception.Response.StatusCode
            }
            switch ($status) {
                0 { Stop-Install "GitHub could not be reached. Check your internet connection and try again.`nDetails: $($_.Exception.Message)" }
                404 { Stop-Install "There is no $name to download right now. A new version may be on its way, so try again in a few minutes." }
                407 { Stop-Install 'The proxy of this network wants a login. Download the setup with your browser instead.' }
                { $_ -in 403, 429 } { Stop-Install 'GitHub is limiting downloads from this network right now. Try again in an hour.' }
                default { Stop-Install "GitHub answered with error $status. Try again in a few minutes." }
            }
        }
        if (-not (Test-Path -LiteralPath $to)) {
            Stop-Install "$name is gone right after the download. Your antivirus may have removed it."
        }
        $to
    }

    function Get-Sha256([byte[]] $bytes, [int] $count) {
        $sha = [Security.Cryptography.SHA256]::Create()
        try { [BitConverter]::ToString($sha.ComputeHash($bytes, 0, $count)).Replace('-', '').ToLowerInvariant() }
        finally { $sha.Dispose() }
    }

    function Get-Blake2b([byte[]] $message) {
        $low = [uint64] 4294967295
        $iv = [uint64[]] ('6a09e667f3bcc908', 'bb67ae8584caa73b', '3c6ef372fe94f82b', 'a54ff53a5f1d36f1',
            '510e527fade682d1', '9b05688c2b3e6c1f', '1f83d9abfb41bd6b', '5be0cd19137e2179' |
            ForEach-Object { [Convert]::ToUInt64($_, 16) })
        $orders = @(
            '0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15', '14 10 4 8 9 15 13 6 1 12 0 2 11 7 5 3'
            '11 8 12 0 5 2 15 13 10 14 3 6 7 1 9 4', '7 9 3 1 13 12 11 14 2 6 5 10 4 0 15 8'
            '9 0 5 7 2 4 10 15 14 1 11 12 6 8 3 13', '2 12 6 10 0 11 8 3 4 13 7 5 15 14 1 9'
            '12 5 1 15 14 13 4 10 0 7 6 3 9 2 8 11', '13 11 7 14 12 1 3 9 5 0 15 4 8 6 2 10'
            '6 15 14 9 11 3 0 8 12 2 13 7 1 4 10 5', '10 2 8 4 7 6 1 5 15 11 9 14 3 12 13 0'
        ) | ForEach-Object { , [int[]] $_.Split(' ') }
        $columns = @((0, 4, 8, 12), (1, 5, 9, 13), (2, 6, 10, 14), (3, 7, 11, 15), (0, 5, 10, 15), (1, 6, 11, 12), (2, 7, 8, 13), (3, 4, 9, 14))
        $h = [uint64[]] $iv.Clone()
        $h[0] = $h[0] -bxor [uint64] 16842816
        $v = New-Object uint64[] 16
        $m = New-Object uint64[] 16
        $blocks = [Math]::Max(1, [int] [Math]::Ceiling($message.Length / 128))
        for ($block = 0; $block -lt $blocks; $block++) {
            $chunk = New-Object byte[] 128
            $length = [Math]::Min(128, $message.Length - 128 * $block)
            [Array]::Copy($message, 128 * $block, $chunk, 0, $length)
            for ($i = 0; $i -lt 16; $i++) { $m[$i] = [BitConverter]::ToUInt64($chunk, 8 * $i) }
            for ($i = 0; $i -lt 8; $i++) { $v[$i] = $h[$i]; $v[$i + 8] = $iv[$i] }
            $v[12] = $v[12] -bxor [uint64] (128 * $block + $length)
            if ($block -eq $blocks - 1) { $v[14] = $v[14] -bxor [uint64]::MaxValue }
            for ($round = 0; $round -lt 12; $round++) {
                $order = $orders[$round % 10]
                for ($i = 0; $i -lt 8; $i++) {
                    $ia, $ib, $ic, $id = $columns[$i]
                    $a = $v[$ia]; $b = $v[$ib]; $c = $v[$ic]; $d = $v[$id]
                    for ($half = 0; $half -lt 2; $half++) {
                        $word = $m[$order[2 * $i + $half]]
                        $sum = ($a -band $low) + ($b -band $low) + ($word -band $low)
                        $a = ((($a -shr 32) + ($b -shr 32) + ($word -shr 32) + ($sum -shr 32)) -shl 32) -bor ($sum -band $low)
                        $d = $d -bxor $a
                        if ($half) { $d = ($d -shr 16) -bor ($d -shl 48) } else { $d = ($d -shr 32) -bor ($d -shl 32) }
                        $sum = ($c -band $low) + ($d -band $low)
                        $c = ((($c -shr 32) + ($d -shr 32) + ($sum -shr 32)) -shl 32) -bor ($sum -band $low)
                        $b = $b -bxor $c
                        if ($half) { $b = ($b -shr 63) -bor ($b -shl 1) } else { $b = ($b -shr 24) -bor ($b -shl 40) }
                    }
                    $v[$ia] = $a; $v[$ib] = $b; $v[$ic] = $c; $v[$id] = $d
                }
            }
            for ($i = 0; $i -lt 8; $i++) { $h[$i] = $h[$i] -bxor $v[$i] -bxor $v[$i + 8] }
        }
        [byte[]] ($h | ForEach-Object { [BitConverter]::GetBytes($_) })
    }

    function ConvertTo-Number([byte[]] $bytes) {
        New-Object System.Numerics.BigInteger (, [byte[]] ($bytes + [byte] 0))
    }

    function Test-Ed25519([byte[]] $key, [byte[]] $signature, [byte[]] $message) {
        $one = [bigint]::One
        $p = [bigint]::Pow(2, 255) - 19
        $order = [bigint]::Pow(2, 252) + [bigint]::Parse('27742317777372353535851937790883648493')
        $d = [bigint]::Parse('37095705934669439343138083508754565189542113879843219016388785533085940283555')
        $gx = [bigint]::Parse('15112221349535400772501151409588531511454012693041857206046113283949847762202')
        $gy = [bigint]::Parse('46316835694926478169428394003475163141307993866256225615783033603165251855960')

        $mod = { param($n) $r = $n % $p; if ($r.Sign -lt 0) { $r + $p } else { $r } }
        $add = {
            param($a, $b)
            $aa = (& $mod ($a[1] - $a[0])) * (& $mod ($b[1] - $b[0])) % $p
            $bb = ($a[1] + $a[0]) * ($b[1] + $b[0]) % $p
            $cc = 2 * $a[3] * $b[3] % $p * $d % $p
            $dd = 2 * $a[2] * $b[2] % $p
            $e = & $mod ($bb - $aa)
            $f = & $mod ($dd - $cc)
            $g = $dd + $cc
            $h = $bb + $aa
            , @(($e * $f % $p), ($g * $h % $p), ($f * $g % $p), ($e * $h % $p))
        }

        $s = ConvertTo-Number $signature[32..63]
        if ($s -ge $order) { return $false }

        $odd = $key[31] -shr 7
        $yBytes = [byte[]] $key.Clone()
        $yBytes[31] = $yBytes[31] -band 127
        $y = ConvertTo-Number $yBytes
        if ($y -ge $p) { return $false }
        $yy = $y * $y % $p
        $xx = (& $mod ($yy - $one)) * [bigint]::ModPow($d * $yy + $one, $p - 2, $p) % $p
        $x = [bigint]::ModPow($xx, ($p + 3) / 8, $p)
        if ($x * $x % $p -ne $xx) { $x = $x * [bigint]::ModPow(2, ($p - 1) / 4, $p) % $p }
        if ($x * $x % $p -ne $xx) { return $false }
        if ([int] ($x % 2) -eq $odd) { $x = & $mod ($p - $x) }

        $sha = [Security.Cryptography.SHA512]::Create()
        try { $k = (ConvertTo-Number $sha.ComputeHash([byte[]] ($signature[0..31] + $key + $message))) % $order }
        finally { $sha.Dispose() }

        $minusKey = @($x, $y, $one, ($x * $y % $p))
        $base = @($gx, $gy, $one, ($gx * $gy % $p))
        $both = & $add $base $minusKey
        $sum = @([bigint]::Zero, $one, $one, [bigint]::Zero)
        for ($bit = 252; $bit -ge 0; $bit--) {
            $sum = & $add $sum $sum
            $inS = -not ($s -shr $bit).IsEven
            $inK = -not ($k -shr $bit).IsEven
            if ($inS -and $inK) { $sum = & $add $sum $both }
            elseif ($inS) { $sum = & $add $sum $base }
            elseif ($inK) { $sum = & $add $sum $minusKey }
        }
        $z = [bigint]::ModPow($sum[2], $p - 2, $p)
        $rx = $sum[0] * $z % $p
        $point = [byte[]] (($sum[1] * $z % $p).ToByteArray() + (New-Object byte[] 32))[0..31]
        if (-not $rx.IsEven) { $point[31] = $point[31] -bor 128 }
        [BitConverter]::ToString($point) -eq [BitConverter]::ToString($signature[0..31])
    }

    function Test-Signed([string] $file, [string] $signatureFile) {
        $lines = [IO.File]::ReadAllLines($signatureFile)
        if ($lines.Count -lt 2) { return $false }
        try { $signature = [Convert]::FromBase64String($lines[1].Trim()) } catch { return $false }
        if ($signature.Length -ne 74 -or $signature[0] -ne 0x45 -or $signature[1] -ne 0x44) { return $false }
        $id = [BitConverter]::ToString($signature, 2, 8)
        $message = Get-Blake2b ([IO.File]::ReadAllBytes($file))
        foreach ($text in $keys) {
            $key = [Convert]::FromBase64String($text)
            if ([BitConverter]::ToString($key, 2, 8) -eq $id) {
                return Test-Ed25519 ([byte[]] $key[10..41]) ([byte[]] $signature[10..73]) $message
            }
        }
        $false
    }

    $folder = $null
    try {
        if ($PSVersionTable.PSVersion -lt [version] '5.1') {
            Stop-Install 'This needs PowerShell 5.1, which comes with Windows 10 and 11.'
        }
        if ($env:OS -ne 'Windows_NT' -or -not [Environment]::Is64BitOperatingSystem -or [Environment]::OSVersion.Version.Major -lt 10) {
            Stop-Install 'Plumecord needs 64-bit Windows 10 or 11.'
        }
        if ($releases -notmatch '^(https://[^\s@]+|http://(127\.0\.0\.1|localhost)(:\d+)?(/[^\s@]*)?)$') {
            Stop-Install 'PLUMECORD_RELEASES has to be an https address.'
        }
        if ([Net.ServicePointManager]::SecurityProtocol -ne 0) {
            [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        }
        try { Add-Type -AssemblyName System.Numerics } catch { Write-Debug $_ }

        $folder = Join-Path ([IO.Path]::GetTempPath()) ('plumecord-setup-' + [Guid]::NewGuid().ToString('N'))
        $null = New-Item -ItemType Directory -Path $folder

        Write-Host ''
        Write-Host 'Plumecord' -ForegroundColor Cyan
        Write-Host 'This downloads the setup from GitHub, checks it and opens it.'
        Write-Host ''
        $manifestFile = Get-Asset 'latest/download' 'update.json' $folder
        $signatureFile = Get-Asset 'latest/download' 'update.json.minisig' $folder
        if (-not (Test-Signed $manifestFile $signatureFile)) {
            Stop-Install "The signature of this release is not right, so nothing was opened.`nTry again in a few minutes. If it stays like this, tell us at https://github.com/niccsprojects/plumecord/issues"
        }
        $manifest = [IO.File]::ReadAllText($manifestFile) | ConvertFrom-Json
        $version = [string] $manifest.version
        $launcher = @($manifest.files | Where-Object { $_.path -ceq 'plumecord.exe' })
        if ($version -notmatch '^[0-9A-Za-z.+-]+$' -or $launcher.Count -ne 1) {
            Stop-Install 'This release has no setup that this script understands. Download the setup with your browser instead.'
        }

        Write-Host "Downloading Plumecord $version, about 25 MB"
        $from = 'download/' + [Uri]::EscapeDataString("v$version")
        $setup = Get-Asset $from 'Plumecord-Setup.exe' $folder
        $sums = [IO.File]::ReadAllLines((Get-Asset $from 'SHA256SUMS.txt' $folder))

        Write-Host 'Checking its hash and signature'
        $bytes = [IO.File]::ReadAllBytes($setup)
        $hash = Get-Sha256 $bytes $bytes.Length
        if ($sums -cnotcontains "$hash  Plumecord-Setup.exe") {
            Stop-Install 'The download is damaged, so nothing was opened. Try again.'
        }
        $size = [int] $launcher[0].size
        if ($bytes.Length -lt $size -or (Get-Sha256 $bytes $size) -cne $launcher[0].sha256) {
            Stop-Install "This setup doesn't match the signed release, so nothing was opened. Please report it privately at https://github.com/niccsprojects/plumecord/security/advisories/new"
        }
        $bytes = $null

        if ($checkOnly) {
            Write-Host "Plumecord $version checks out, SHA-256 $hash" -ForegroundColor Green
            return
        }
        Write-Host 'Everything checks out. The setup opens now, continue in its window.' -ForegroundColor Green
        try {
            $running = Start-Process -FilePath $setup -PassThru
        } catch {
            Stop-Install "Windows or your antivirus did not let the setup start.`nDetails: $($_.Exception.Message)"
        }
        $running.WaitForExit()
    } catch {
        Write-Host ''
        if ($_.Exception.Data['plumecord']) {
            Write-Host $_.Exception.Message -ForegroundColor Red
        } else {
            Write-Host "Something went wrong, so nothing was opened.`nDetails: $($_.Exception.Message)" -ForegroundColor Red
        }
        Write-Host 'The setup is also here: https://github.com/niccsprojects/plumecord/releases/latest'
        if ($checkOnly) { throw 'the check failed' }
    } finally {
        if ($folder) { Remove-Item -LiteralPath $folder -Recurse -Force -ErrorAction SilentlyContinue }
    }
}
