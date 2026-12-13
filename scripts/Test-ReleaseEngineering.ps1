[CmdletBinding()]
param(
    [string]$BinaryPath,
    [string]$ArtifactDirectory,

    # Check the artifact directory against the signed package contract.
    [switch]$Signed,

    # Check a folder of the Linux packages a tagged release gets, and nothing
    # else: linux.yml runs this before it attaches them.
    [string]$ReleaseDirectory
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$repositoryRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$expectedExtensions = @('.csv', '.jsonl', '.log', '.ndjson', '.tsv')

function Assert-True {
    param(
        [Parameter(Mandatory = $true)]
        [bool]$Condition,

        [Parameter(Mandatory = $true)]
        [string]$Message
    )

    if (-not $Condition) {
        throw $Message
    }
}

function Assert-Matches {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Text,

        [Parameter(Mandatory = $true)]
        [string]$Pattern,

        [Parameter(Mandatory = $true)]
        [string]$Message
    )

    Assert-True -Condition ([regex]::IsMatch($Text, $Pattern)) -Message $Message
}

function Test-PowerShellParsing {
    $parseFailures = @()
    $scripts = @(
        Get-ChildItem -LiteralPath (Join-Path $repositoryRoot 'scripts') -Filter '*.ps1' -File
        Get-ChildItem -LiteralPath (Join-Path $repositoryRoot 'installer') -Filter '*.ps1' -File
        Get-ChildItem -LiteralPath (Join-Path $repositoryRoot 'tests/qa') -Filter '*.ps1' -File
    )
    foreach ($script in $scripts) {
        $tokens = $null
        $errors = $null
        [void][System.Management.Automation.Language.Parser]::ParseFile(
            $script.FullName,
            [ref]$tokens,
            [ref]$errors
        )
        foreach ($parseError in @($errors)) {
            $parseFailures += "$($script.FullName): $($parseError.Message)"
        }
    }
    Assert-True -Condition ($parseFailures.Count -eq 0) `
        -Message ("PowerShell parser failures:`n" + ($parseFailures -join "`n"))
}

function Get-DeclaredExtensions {
    param(
        [Parameter(Mandatory = $true)]
        [string]$ScriptText
    )

    $block = [regex]::Match(
        $ScriptText,
        '(?ms)\$supportedExtensions\s*=\s*@\((?<body>.*?)\)'
    )
    Assert-True -Condition $block.Success -Message 'Association allow-list was not found.'
    @(
        [regex]::Matches($block.Groups['body'].Value, "'(?<extension>\.[^']+)'") |
            ForEach-Object { $_.Groups['extension'].Value } |
            Sort-Object
    )
}

function Test-InstallerContract {
    $installPath = Join-Path $repositoryRoot 'installer/Install-LeanRows.ps1'
    $uninstallPath = Join-Path $repositoryRoot 'installer/Uninstall-LeanRows.ps1'
    $installText = [System.IO.File]::ReadAllText($installPath)
    $uninstallText = [System.IO.File]::ReadAllText($uninstallPath)

    $tokens = $null
    $parseErrors = $null
    $installAst = [System.Management.Automation.Language.Parser]::ParseFile(
        $installPath, [ref]$tokens, [ref]$parseErrors
    )
    Assert-True -Condition (@($parseErrors).Count -eq 0) `
        -Message 'Installer could not be parsed for its registry binding contract.'
    $setRegistryString = $installAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Set-RegistryString'
        }, $true)
    Assert-True -Condition ($null -ne $setRegistryString) `
        -Message 'Set-RegistryString was not found in the installer.'
    $installGetNamedState = $installAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Get-RegistryNamedValueState'
        }, $true)
    Assert-True -Condition ($null -ne $installGetNamedState) `
        -Message 'Installer named registry-state reader was not found.'
    $installGetDefaultState = $installAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Get-RegistryDefaultState'
        }, $true)
    Assert-True -Condition ($null -ne $installGetDefaultState) `
        -Message 'Installer default registry-state reader was not found.'
    $nameParameter = @($setRegistryString.Body.ParamBlock.Parameters |
            Where-Object { $_.Name.VariablePath.UserPath -eq 'Name' })
    Assert-True -Condition ($nameParameter.Count -eq 1 -and
        @($nameParameter[0].Attributes.TypeName.FullName) -contains 'AllowEmptyString') `
        -Message 'Set-RegistryString Name must allow an empty registry default-value name.'

    $ensureRegistryKey = $installAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Ensure-RegistryKey'
        }, $true)
    $setRegistryDword = $installAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Set-RegistryDword'
        }, $true)
    Assert-True -Condition ($null -ne $ensureRegistryKey -and
        $null -ne $setRegistryDword) `
        -Message 'Safe registry-key creation or DWORD writing helper is missing.'

    $registryProbe = @{
        Values = @{}
        NewItems = 0
        DestructiveRecreates = 0
    }
    & {
        param($ensureText, $stringText, $dwordText, $state)

        function Test-Path {
            param([string]$LiteralPath)
            return $state.Values.ContainsKey($LiteralPath)
        }

        function New-Item {
            param([string]$Path, [switch]$Force)
            if ($state.Values.ContainsKey($Path)) {
                # Model the registry provider behavior that triggered the live
                # defect: force-creating an existing key clears its values.
                $state.DestructiveRecreates++
                $state.Values[$Path] = @{}
            }
            else {
                $state.NewItems++
                $state.Values[$Path] = @{}
            }
        }
        function Set-Item {
            param([string]$Path, [AllowEmptyString()][string]$Value)
            if (-not $state.Values.ContainsKey($Path)) {
                throw 'Mocked default-value write targeted a missing key.'
            }
            $state.Values[$Path][''] = $Value
        }
        function New-ItemProperty {
            param(
                [string]$Path,
                [string]$Name,
                [AllowEmptyString()][string]$Value,
                [string]$PropertyType,
                [switch]$Force
            )
            if (-not $state.Values.ContainsKey($Path)) {
                throw 'Mocked named-value write targeted a missing key.'
            }
            $state.Values[$Path][$Name] = $Value
        }

        . ([scriptblock]::Create($ensureText))
        . ([scriptblock]::Create($stringText))
        . ([scriptblock]::Create($dwordText))
        Set-RegistryString -Path 'HKCU:\LeanRowsBindingTest\DefaultIcon' `
            -Name '' -Value 'leanrows.exe,0'
        Set-RegistryString -Path 'HKCU:\LeanRowsBindingTest\SupportedTypes' `
            -Name '.csv' -Value ''
        Set-RegistryString -Path 'HKCU:\LeanRowsBindingTest\SupportedTypes' `
            -Name '.tsv' -Value ''
        Set-RegistryString -Path 'HKCU:\LeanRowsBindingTest\Uninstall' `
            -Name 'DisplayName' -Value 'LeanRows'
        Set-RegistryDword -Path 'HKCU:\LeanRowsBindingTest\Uninstall' `
            -Name 'NoModify' -Value 1
    } $ensureRegistryKey.Extent.Text $setRegistryString.Extent.Text `
        $setRegistryDword.Extent.Text $registryProbe
    Assert-True -Condition ($registryProbe.NewItems -eq 3 -and
        $registryProbe.DestructiveRecreates -eq 0 -and
        $registryProbe.Values['HKCU:\LeanRowsBindingTest\DefaultIcon'][''] -eq
            'leanrows.exe,0' -and
        $registryProbe.Values['HKCU:\LeanRowsBindingTest\SupportedTypes'].ContainsKey('.csv') -and
        $registryProbe.Values['HKCU:\LeanRowsBindingTest\SupportedTypes'].ContainsKey('.tsv') -and
        $registryProbe.Values['HKCU:\LeanRowsBindingTest\Uninstall']['DisplayName'] -eq
            'LeanRows' -and
        $registryProbe.Values['HKCU:\LeanRowsBindingTest\Uninstall']['NoModify'] -eq 1) `
        -Message 'Repeated registry writes recreated a key or cleared a prior value.'

    $setExtensionDefault = $installAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Set-ExtensionDefault'
        }, $true)
    Assert-True -Condition ($null -ne $setExtensionDefault) `
        -Message 'Set-ExtensionDefault was not found in the installer.'

    $uninstallTokens = $null
    $uninstallParseErrors = $null
    $uninstallAst = [System.Management.Automation.Language.Parser]::ParseFile(
        $uninstallPath, [ref]$uninstallTokens, [ref]$uninstallParseErrors
    )
    Assert-True -Condition (@($uninstallParseErrors).Count -eq 0) `
        -Message 'Uninstaller could not be parsed for its default-restore contract.'
    $restoreExtensionDefault = $uninstallAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Restore-ExtensionDefault'
        }, $true)
    Assert-True -Condition ($null -ne $restoreExtensionDefault) `
        -Message 'Restore-ExtensionDefault was not found in the uninstaller.'
    $uninstallGetNamedState = $uninstallAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Get-RegistryNamedValueState'
        }, $true)
    Assert-True -Condition ($null -ne $uninstallGetNamedState) `
        -Message 'Uninstaller named registry-state reader was not found.'
    $removeRegistryKeyIfEmpty = $uninstallAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Remove-RegistryKeyIfEmpty'
        }, $true)
    Assert-True -Condition ($null -ne $removeRegistryKeyIfEmpty) `
        -Message 'Conditional application-root cleanup helper was not found.'
    $setRegistryDefaultValue = $uninstallAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Set-RegistryDefaultValue'
        }, $true)
    $removeRegistryDefaultValue = $uninstallAst.Find({
            param($node)
            $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                $node.Name -eq 'Remove-RegistryDefaultValue'
        }, $true)
    Assert-True -Condition ($null -ne $setRegistryDefaultValue -and
        $null -ne $removeRegistryDefaultValue) `
        -Message 'Writable default-value restoration helpers are missing.'

    # Exercise the install/restore algorithms against an in-memory model. The
    # probe intentionally never opens or writes the real current-user registry.
    $associationProbe = @{
        Defaults = @{}
        Named = @{}
        UserChoices = @{}
        StateWrites = 0
    }
    & {
        param($installFunctionText, $restoreFunctionText, $state)

        $classesRoot = 'classes'
        $classesSubKeyRoot = 'Software\Classes'
        $fileExtsRoot = 'file-exts'
        $installStateRoot = 'state'
        $probeProgId = 'LeanRows.AssocFile.v1'
        $supportedExtensions = @('.csv', '.tsv', '.jsonl', '.ndjson', '.log')

        function Test-Path {
            param([string]$LiteralPath)
            return $state.UserChoices.ContainsKey($LiteralPath)
        }
        function Get-RegistryDefaultState {
            param([string]$Path, [string]$SubKey)
            $modelPath = $Path
            if ($PSBoundParameters.ContainsKey('SubKey')) {
                if (-not $SubKey.StartsWith($classesSubKeyRoot + '\')) {
                    throw 'Mocked restore escaped the approved Classes subkey.'
                }
                $modelPath = $classesRoot + $SubKey.Substring($classesSubKeyRoot.Length)
            }
            if ($state.Defaults.ContainsKey($modelPath)) {
                return [pscustomobject]@{
                    Present = $true
                    Value = $state.Defaults[$modelPath]
                }
            }
            return [pscustomobject]@{ Present = $false; Value = $null }
        }
        function Get-RegistryNamedValueState {
            param([string]$Path, [string]$Name)
            if ($Name -eq 'ProgId' -and $state.UserChoices.ContainsKey($Path)) {
                return [pscustomobject]@{
                    Present = $true
                    Value = $state.UserChoices[$Path]
                    Kind = [Microsoft.Win32.RegistryValueKind]::String
                }
            }
            $key = $Path + '|' + $Name
            if ($state.Named.ContainsKey($key)) {
                $entry = $state.Named[$key]
                return [pscustomobject]@{
                    Present = $true
                    Value = $entry.Value
                    Kind = $entry.Kind
                }
            }
            return [pscustomobject]@{
                Present = $false
                Value = $null
                Kind = $null
            }
        }
        function Set-RegistryString {
            param(
                [string]$Path,
                [AllowEmptyString()][string]$Name,
                [AllowEmptyString()][string]$Value
            )
            if ($Name.Length -eq 0) {
                $state.Defaults[$Path] = $Value
            }
            else {
                $state.Named[$Path + '|' + $Name] = [pscustomobject]@{
                    Value = $Value
                    Kind = [Microsoft.Win32.RegistryValueKind]::String
                }
                $state.StateWrites++
            }
        }
        function Set-RegistryDword {
            param([string]$Path, [string]$Name, [int]$Value)
            $state.Named[$Path + '|' + $Name] = [pscustomobject]@{
                Value = $Value
                Kind = [Microsoft.Win32.RegistryValueKind]::DWord
            }
            $state.StateWrites++
        }
        function Set-RegistryDefaultValue {
            param([string]$SubKey, [AllowEmptyString()][string]$Value)
            if (-not $SubKey.StartsWith($classesSubKeyRoot + '\')) {
                throw 'Mocked default restore escaped the approved Classes subkey.'
            }
            $modelPath = $classesRoot + $SubKey.Substring($classesSubKeyRoot.Length)
            $state.Defaults[$modelPath] = $Value
        }
        function Remove-RegistryDefaultValue {
            param([string]$SubKey)
            if (-not $SubKey.StartsWith($classesSubKeyRoot + '\')) {
                throw 'Mocked default removal escaped the approved Classes subkey.'
            }
            $modelPath = $classesRoot + $SubKey.Substring($classesSubKeyRoot.Length)
            [void]$state.Defaults.Remove($modelPath)
        }

        . ([scriptblock]::Create($installFunctionText))
        . ([scriptblock]::Create($restoreFunctionText))

        $csvPath = Join-Path $classesRoot '.csv'
        $state.Named['state|csv_HadPrevious'] = [pscustomobject]@{
            Value = 1
            Kind = [Microsoft.Win32.RegistryValueKind]::DWord
        }
        $state.Named['state|csv_Previous'] = [pscustomobject]@{
            Value = 7
            Kind = [Microsoft.Win32.RegistryValueKind]::DWord
        }
        $csvResult = Set-ExtensionDefault -Extension '.csv' `
            -ClassesRoot $classesRoot -FileExtsRoot $fileExtsRoot `
            -InstallStateRoot $installStateRoot -ProgId $probeProgId
        Assert-True -Condition ($csvResult -eq 'DefaultSet' -and
            $state.Defaults[$csvPath] -eq $probeProgId -and
            $state.Named['state|csv_HadPrevious'].Value -eq 0 -and
            $state.Named['state|csv_HadPrevious'].Kind -eq
                [Microsoft.Win32.RegistryValueKind]::DWord -and
            $state.Named['state|csv_Previous'].Value -eq '' -and
            $state.Named['state|csv_Previous'].Kind -eq
                [Microsoft.Win32.RegistryValueKind]::String) `
            -Message 'Empty direct-default state was not captured safely.'

        $writesAfterFirstInstall = $state.StateWrites
        $csvReinstallResult = Set-ExtensionDefault -Extension '.csv' `
            -ClassesRoot $classesRoot -FileExtsRoot $fileExtsRoot `
            -InstallStateRoot $installStateRoot -ProgId $probeProgId
        Assert-True -Condition ($csvReinstallResult -eq 'DefaultSet' -and
            $state.StateWrites -eq $writesAfterFirstInstall -and
            $state.Named['state|csv_HadPrevious'].Value -eq 0 -and
            $state.Named['state|csv_Previous'].Value -ne $probeProgId) `
            -Message 'Reinstall recorded LeanRows as its own previous handler.'

        $tsvPath = Join-Path $classesRoot '.tsv'
        $state.Defaults[$tsvPath] = 'Excel.CSV'
        $state.Named['state|tsv_HadPrevious'] = [pscustomobject]@{
            Value = 1
            Kind = [Microsoft.Win32.RegistryValueKind]::DWord
        }
        $state.Named['state|tsv_Previous'] = [pscustomobject]@{
            Value = $probeProgId
            Kind = [Microsoft.Win32.RegistryValueKind]::String
        }
        $tsvResult = Set-ExtensionDefault -Extension '.tsv' `
            -ClassesRoot $classesRoot -FileExtsRoot $fileExtsRoot `
            -InstallStateRoot $installStateRoot -ProgId $probeProgId
        Assert-True -Condition ($tsvResult -eq 'DefaultSet' -and
            $state.Defaults[$tsvPath] -eq $probeProgId -and
            $state.Named['state|tsv_HadPrevious'].Value -eq 1 -and
            $state.Named['state|tsv_HadPrevious'].Kind -eq
                [Microsoft.Win32.RegistryValueKind]::DWord -and
            $state.Named['state|tsv_Previous'].Value -eq 'Excel.CSV' -and
            $state.Named['state|tsv_Previous'].Kind -eq
                [Microsoft.Win32.RegistryValueKind]::String) `
            -Message 'A legacy self-predecessor was not replaced by the current handler.'

        $logPath = Join-Path $classesRoot '.log'
        $logChoicePath = Join-Path (Join-Path $fileExtsRoot '.log') 'UserChoice'
        $state.UserChoices[$logChoicePath] = 'Applications\notepad.exe'
        $logResult = Set-ExtensionDefault -Extension '.log' `
            -ClassesRoot $classesRoot -FileExtsRoot $fileExtsRoot `
            -InstallStateRoot $installStateRoot -ProgId $probeProgId
        Assert-True -Condition ($logResult -eq 'UserChoicePreserved' -and
            -not $state.Defaults.ContainsKey($logPath) -and
            -not $state.Named.ContainsKey('state|log_HadPrevious') -and
            $state.UserChoices[$logChoicePath] -eq 'Applications\notepad.exe') `
            -Message 'A protected UserChoice was not preserved without direct-default writes.'

        $jsonlPath = Join-Path $classesRoot '.jsonl'
        $jsonlChoicePath = Join-Path (Join-Path $fileExtsRoot '.jsonl') 'UserChoice'
        $state.UserChoices[$jsonlChoicePath] = $probeProgId
        $jsonlResult = Set-ExtensionDefault -Extension '.jsonl' `
            -ClassesRoot $classesRoot -FileExtsRoot $fileExtsRoot `
            -InstallStateRoot $installStateRoot -ProgId $probeProgId
        Assert-True -Condition ($jsonlResult -eq 'AlreadySelected' -and
            -not $state.Defaults.ContainsKey($jsonlPath)) `
            -Message 'An existing protected LeanRows selection was not recognized.'

        $ndjsonPath = Join-Path $classesRoot '.ndjson'
        $state.Named['state|ndjson_HadPrevious'] = [pscustomobject]@{
            Value = '1'
            Kind = [Microsoft.Win32.RegistryValueKind]::String
        }
        $state.Named['state|ndjson_Previous'] = [pscustomobject]@{
            Value = $probeProgId
            Kind = [Microsoft.Win32.RegistryValueKind]::String
        }
        [void](Set-ExtensionDefault -Extension '.ndjson' `
                -ClassesRoot $classesRoot -FileExtsRoot $fileExtsRoot `
                -InstallStateRoot $installStateRoot -ProgId $probeProgId)
        Assert-True -Condition (
            $state.Named['state|ndjson_HadPrevious'].Value -eq 0 -and
            $state.Named['state|ndjson_HadPrevious'].Kind -eq
                [Microsoft.Win32.RegistryValueKind]::DWord -and
            $state.Named['state|ndjson_Previous'].Value -eq '' -and
            $state.Named['state|ndjson_Previous'].Kind -eq
                [Microsoft.Win32.RegistryValueKind]::String) `
            -Message 'Installer trusted a REG_SZ HadPrevious flag during repair.'
        $state.Defaults[$ndjsonPath] = 'User.NewHandler'

        $state.Named['state|csv_HadPrevious'] = [pscustomobject]@{
            Value = '1'
            Kind = [Microsoft.Win32.RegistryValueKind]::String
        }
        $state.Named['state|csv_Previous'] = [pscustomobject]@{
            Value = 'Hijacked.Handler'
            Kind = [Microsoft.Win32.RegistryValueKind]::String
        }

        $tsvRestore = Restore-ExtensionDefault -Extension '.tsv' `
            -ClassesSubKeyRoot $classesSubKeyRoot `
            -InstallStateRoot $installStateRoot `
            -ProgId $probeProgId
        $csvRestore = Restore-ExtensionDefault -Extension '.csv' `
            -ClassesSubKeyRoot $classesSubKeyRoot `
            -InstallStateRoot $installStateRoot `
            -ProgId $probeProgId
        $ndjsonRestore = Restore-ExtensionDefault -Extension '.ndjson' `
            -ClassesSubKeyRoot $classesSubKeyRoot `
            -InstallStateRoot $installStateRoot `
            -ProgId $probeProgId
        Assert-True -Condition ($tsvRestore -eq 'Restored' -and
            $state.Defaults[$tsvPath] -eq 'Excel.CSV') `
            -Message 'Uninstall did not restore the recorded direct default.'
        Assert-True -Condition ($csvRestore -eq 'Removed' -and
            -not $state.Defaults.ContainsKey($csvPath)) `
            -Message 'Uninstall did not remove a LeanRows default with no predecessor.'
        Assert-True -Condition ($ndjsonRestore -eq 'Preserved' -and
            $state.Defaults[$ndjsonPath] -eq 'User.NewHandler') `
            -Message 'Uninstall overwrote a later user default selection.'
    } $setExtensionDefault.Extent.Text $restoreExtensionDefault.Extent.Text $associationProbe

    foreach ($valueWriter in @(
            $setRegistryString,
            $setRegistryDword,
            $setRegistryDefaultValue
        )) {
        Assert-True -Condition (-not [regex]::IsMatch(
                $valueWriter.Extent.Text,
                '(?im)^\s*New-Item\s+[^\r\n]*-Force')) `
            -Message "$($valueWriter.Name) must not force-create an existing registry key."
    }
    Assert-Matches -Text $ensureRegistryKey.Extent.Text `
        -Pattern '(?s)if\s*\(-not\s*\(Test-Path\s+-LiteralPath\s+\$Path\)\).*?New-Item\s+-Path\s+\$Path\s+-Force' `
        -Message 'Registry key creation is not gated on exact key absence.'
    $installerForceCreates = @([regex]::Matches(
            $installText,
            '(?im)^\s*New-Item\s+[^\r\n]*-Force'))
    Assert-True -Condition ($installerForceCreates.Count -eq 1) `
        -Message 'Installer has an unaudited force-create outside Ensure-RegistryKey.'
    Assert-True -Condition (-not [regex]::IsMatch(
            $uninstallText,
            '(?im)^\s*New-Item\s+[^\r\n]*-Force')) `
        -Message 'Uninstaller must not force-create registry keys during restoration.'

    Assert-Matches -Text $setRegistryDefaultValue.Extent.Text `
        -Pattern 'CurrentUser\.CreateSubKey\(\$SubKey\)' `
        -Message 'Default restoration does not open the exact HKCU subkey safely.'
    Assert-Matches -Text $removeRegistryDefaultValue.Extent.Text `
        -Pattern 'CurrentUser\.OpenSubKey\(\$SubKey,\s*\$true\)' `
        -Message 'Default removal does not open the exact HKCU subkey writable.'
    Assert-Matches -Text $removeRegistryDefaultValue.Extent.Text `
        -Pattern '\.DeleteValue\('''',\s*\$false\)' `
        -Message 'Default removal does not delete only the unnamed registry value.'
    foreach ($writableHelper in @(
            $setRegistryDefaultValue,
            $removeRegistryDefaultValue
        )) {
        Assert-True -Condition (-not $writableHelper.Extent.Text.Contains('Get-Item')) `
            -Message "$($writableHelper.Name) must not use a read-only provider key."
        Assert-Matches -Text $writableHelper.Extent.Text `
            -Pattern '(?s)finally\s*\{\s*\$key\.Dispose\(\)' `
            -Message "$($writableHelper.Name) does not dispose its writable registry key."
    }
    Assert-Matches -Text $restoreExtensionDefault.Extent.Text `
        -Pattern '\$ClassesSubKeyRoot\s+-ne\s+''Software\\Classes''' `
        -Message 'Default restore is not pinned to the per-user Classes subkey.'
    Assert-Matches -Text $restoreExtensionDefault.Extent.Text `
        -Pattern '\$supportedExtensions\s+-notcontains\s+\$Extension' `
        -Message 'Default restore does not enforce the supported-extension allow-list.'
    foreach ($namedStateReader in @(
            $installGetNamedState,
            $uninstallGetNamedState
        )) {
        Assert-Matches -Text $namedStateReader.Extent.Text `
            -Pattern '\.GetValueKind\(\$Name\)' `
            -Message "$($namedStateReader.Name) does not preserve registry value kinds."
        Assert-Matches -Text $namedStateReader.Extent.Text `
            -Pattern '(?s)finally\s*\{\s*\$key\.Dispose\(\)' `
            -Message "$($namedStateReader.Name) does not dispose its registry key."
    }
    Assert-Matches -Text $installGetDefaultState.Extent.Text `
        -Pattern '(?s)finally\s*\{\s*\$key\.Dispose\(\)' `
        -Message 'Installer default-state reader does not dispose its registry key.'
    Assert-Matches -Text $removeRegistryKeyIfEmpty.Extent.Text `
        -Pattern '\.GetSubKeyNames\(\)' `
        -Message 'Application-root cleanup does not inspect children through its key.'
    Assert-Matches -Text $removeRegistryKeyIfEmpty.Extent.Text `
        -Pattern '(?s)finally\s*\{\s*\$key\.Dispose\(\).*?Remove-Item' `
        -Message 'Application-root cleanup does not dispose its key before removal.'
    Assert-Matches -Text $setExtensionDefault.Extent.Text `
        -Pattern 'elseif\s*\(-not\s+\$stateValid\s+-or\s+\$recordedSelfAsPrevious\)' `
        -Message 'Installer does not repair a self-predecessor for a current other handler.'
    Assert-Matches -Text $setExtensionDefault.Extent.Text `
        -Pattern 'RegistryValueKind\]::DWord' `
        -Message 'Installer does not require a DWORD HadPrevious flag.'
    Assert-Matches -Text $setExtensionDefault.Extent.Text `
        -Pattern 'RegistryValueKind\]::String' `
        -Message 'Installer does not require a string Previous value.'
    Assert-Matches -Text $restoreExtensionDefault.Extent.Text `
        -Pattern 'RegistryValueKind\]::DWord' `
        -Message 'Uninstaller does not require a DWORD HadPrevious flag.'
    Assert-Matches -Text $restoreExtensionDefault.Extent.Text `
        -Pattern 'RegistryValueKind\]::String' `
        -Message 'Uninstaller does not require a string Previous value.'

    foreach ($text in @($installText, $uninstallText)) {
        $actualExtensions = @(Get-DeclaredExtensions -ScriptText $text)
        Assert-True -Condition (($actualExtensions -join ',') -eq ($expectedExtensions -join ',')) `
            -Message "Association set differs from the approved allow-list: $($actualExtensions -join ', ')"
    }

    Assert-Matches -Text $installText `
        -Pattern 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts' `
        -Message 'Installer does not inspect the fixed per-user FileExts root.'
    Assert-Matches -Text $setExtensionDefault.Extent.Text `
        -Pattern 'Test-Path\s+-LiteralPath\s+\$userChoicePath' `
        -Message 'Installer does not gate direct defaults on protected UserChoice presence.'
    Assert-True -Condition (-not [regex]::IsMatch(
            $setExtensionDefault.Extent.Text,
            '(?im)^\s*(?:New-Item(?:Property)?|Set-Item|Set-Registry(?:String|Dword)|Remove-Item(?:Property)?)\b[^\r\n]*\$userChoicePath')) `
        -Message 'Installer must never mutate or delete the protected UserChoice key.'
    Assert-True -Condition (-not $uninstallText.Contains('UserChoice')) `
        -Message 'Uninstaller must never read or write the protected UserChoice key.'
    Assert-True -Condition (-not [regex]::IsMatch(
            $installText,
            "(?m)^\s*'\.txt'\s*(?:,|$)")) `
        -Message 'Installer must not claim .txt.'
    $expectedOpenCommand = @'
$openCommand = '"' + $executablePath + '" "%1"'
'@.Trim()
    Assert-True -Condition $installText.Contains($expectedOpenCommand) `
        -Message 'Open command must quote both the executable and the file argument.'
    Assert-Matches -Text $installText -Pattern 'HKCU:\\Software\\RegisteredApplications' `
        -Message 'Per-user RegisteredApplications capability is missing.'
    Assert-Matches -Text $installText -Pattern 'OpenWithProgids' `
        -Message 'OpenWithProgids registration is missing.'
    Assert-Matches -Text $installText `
        -Pattern '(?s)foreach\s*\(\$extension\s+in\s+\$supportedExtensions\).*?OpenWithProgids.*?Set-ExtensionDefault' `
        -Message 'Every supported extension must receive Open With registration before default handling.'
    Assert-Matches -Text $installText -Pattern 'Software\\LeanRows\\InstallState' `
        -Message 'Installer does not use an owned direct-default state key.'
    Assert-Matches -Text $installText `
        -Pattern 'if\s*\(\$OpenDefaultApps\s+-and\s+\$protectedSelections\.Count\s+-gt\s+0\)' `
        -Message 'Default Apps must open only when protected selections need consent.'
    Assert-Matches -Text $installText `
        -Pattern 'CurrentVersion\\Uninstall\\LeanRows' `
        -Message 'Per-user Installed Apps registration is missing.'
    Assert-Matches -Text $installText -Pattern 'LeanRows\.lnk' `
        -Message 'Current-user Start Menu shortcut creation is missing.'
    Assert-Matches -Text $uninstallText `
        -Pattern 'CurrentVersion\\Uninstall\\LeanRows' `
        -Message 'Uninstaller does not remove the owned Installed Apps registration.'
    Assert-Matches -Text $uninstallText -Pattern 'LeanRows\.lnk' `
        -Message 'Uninstaller does not remove the owned Start Menu shortcut.'
    Assert-Matches -Text $uninstallText -Pattern 'allowedInstalledFiles' `
        -Message 'Uninstaller file allow-list is missing.'
    Assert-Matches -Text $uninstallText -Pattern 'Restore-ExtensionDefault' `
        -Message 'Uninstaller does not restore safe direct-default state.'
    Assert-Matches -Text $uninstallText `
        -Pattern 'Remove-OwnedRegistryTree\s+-Path\s+\$installStateRoot' `
        -Message 'Uninstaller does not remove its owned direct-default state.'
    Assert-Matches -Text $uninstallText `
        -Pattern 'Remove-RegistryKeyIfEmpty\s+-Path\s+\$appRoot' `
        -Message 'Uninstaller does not conditionally clean its empty application root.'
    Assert-True -Condition (-not [regex]::IsMatch(
            $uninstallText,
            '(?i)Remove-Item\s+-LiteralPath\s+\$installRoot\s+-Recurse')) `
        -Message 'Uninstaller must not recursively delete the installation directory.'
}

function Test-WindowsSourceContract {
    $mainText = [System.IO.File]::ReadAllText(
        (Join-Path $repositoryRoot 'crates/leanrows-app/src/main.rs')
    )
    $buildText = [System.IO.File]::ReadAllText(
        (Join-Path $repositoryRoot 'crates/leanrows-app/build_support.rs')
    )
    $resourceText = [System.IO.File]::ReadAllText(
        (Join-Path $repositoryRoot 'crates/leanrows-app/resources/leanrows.rc')
    )
    $manifestText = [System.IO.File]::ReadAllText(
        (Join-Path $repositoryRoot 'crates/leanrows-app/resources/leanrows.manifest')
    )
    Assert-Matches -Text $mainText `
        -Pattern '(?s)cfg_attr\(\s*all\(windows, not\(debug_assertions\)\),\s*windows_subsystem = "windows"' `
        -Message 'The packaged release is not configured as a release-only Windows GUI subsystem.'
    Assert-True -Condition $buildText.Contains('.env_remove("INCLUDE")') `
        -Message 'Resource compilation must not inherit an ambient Windows SDK INCLUDE path.'
    Assert-True -Condition $resourceText.Contains('#include "leanrows-version.rc"') `
        -Message 'The deterministic generated VERSIONINFO resource is not included.'
    Assert-Matches -Text $resourceText `
        -Pattern '(?s)#define IDR_ACCELERATORS 102.*?IDR_ACCELERATORS ACCELERATORS\s*BEGIN\s*"O",\s*ID_FILE_OPEN,\s*VIRTKEY,\s*CONTROL\s*0x74,\s*ID_FILE_RELOAD,\s*VIRTKEY\s*"C",\s*ID_EDIT_COPY,\s*VIRTKEY,\s*CONTROL\s*"F",\s*ID_EDIT_FIND,\s*VIRTKEY,\s*CONTROL\s*0x72,\s*ID_EDIT_FIND_NEXT,\s*VIRTKEY\s*0x72,\s*ID_EDIT_FIND_PREVIOUS,\s*VIRTKEY,\s*SHIFT\s*"G",\s*ID_EDIT_GOTO,\s*VIRTKEY,\s*CONTROL\s*"W",\s*ID_TAB_CLOSE,\s*VIRTKEY,\s*CONTROL\s*0x73,\s*ID_TAB_CLOSE,\s*VIRTKEY,\s*CONTROL\s*0x09,\s*ID_TAB_NEXT,\s*VIRTKEY,\s*CONTROL\s*0x09,\s*ID_TAB_PREVIOUS,\s*VIRTKEY,\s*CONTROL,\s*SHIFT\s*0x22,\s*ID_TAB_NEXT,\s*VIRTKEY,\s*CONTROL\s*0x21,\s*ID_TAB_PREVIOUS,\s*VIRTKEY,\s*CONTROL\s*0x22,\s*ID_SHEET_NEXT,\s*VIRTKEY,\s*ALT\s*0x21,\s*ID_SHEET_PREVIOUS,\s*VIRTKEY,\s*ALT\s*"1",\s*ID_TAB_SELECT_FIRST,\s*VIRTKEY,\s*CONTROL\s*"2",\s*142,\s*VIRTKEY,\s*CONTROL\s*"3",\s*143,\s*VIRTKEY,\s*CONTROL\s*"4",\s*144,\s*VIRTKEY,\s*CONTROL\s*"5",\s*145,\s*VIRTKEY,\s*CONTROL\s*"6",\s*146,\s*VIRTKEY,\s*CONTROL\s*"7",\s*147,\s*VIRTKEY,\s*CONTROL\s*"8",\s*148,\s*VIRTKEY,\s*CONTROL\s*"9",\s*ID_TAB_SELECT_LAST,\s*VIRTKEY,\s*CONTROL\s*"T",\s*ID_VIEW_THEME,\s*VIRTKEY,\s*CONTROL,\s*SHIFT\s*0xBB,\s*ID_VIEW_ZOOM_IN,\s*VIRTKEY,\s*CONTROL\s*0xBB,\s*ID_VIEW_ZOOM_IN,\s*VIRTKEY,\s*CONTROL,\s*SHIFT\s*0x6B,\s*ID_VIEW_ZOOM_IN,\s*VIRTKEY,\s*CONTROL\s*0xBD,\s*ID_VIEW_ZOOM_OUT,\s*VIRTKEY,\s*CONTROL\s*0x6D,\s*ID_VIEW_ZOOM_OUT,\s*VIRTKEY,\s*CONTROL\s*"0",\s*ID_VIEW_ZOOM_RESET,\s*VIRTKEY,\s*CONTROL\s*0x60,\s*ID_VIEW_ZOOM_RESET,\s*VIRTKEY,\s*CONTROL\s*0xBF,\s*ID_VIEW_SETTINGS,\s*VIRTKEY,\s*CONTROL\s*0x70,\s*ID_VIEW_SETTINGS,\s*VIRTKEY\s*END' `
        -Message 'The embedded accelerator table does not preserve the approved keyboard command map.'
    Assert-True -Condition (-not [regex]::IsMatch(
            $resourceText,
            '(?im)^\s*#include\s*[<"](?:windows|winuser)\.h[>"]')) `
        -Message 'Resource compilation must not depend on Windows SDK headers.'

    $nativeText = [System.IO.File]::ReadAllText(
        (Join-Path $repositoryRoot 'crates/leanrows-win32/src/native.rs')
    )
    Assert-Matches -Text $nativeText -Pattern '\bLoadAcceleratorsW\s*\(' `
        -Message 'Native startup does not load the embedded accelerator table.'
    Assert-True -Condition (-not [regex]::IsMatch(
            $nativeText,
            '\bCreateAcceleratorTable[AW]?\s*\(')) `
        -Message 'Native startup must not recreate the CI-fragile runtime accelerator table.'
    $acceleratorCommandIds = [ordered]@{
        ID_FILE_OPEN = 100; ID_FILE_RELOAD = 101; ID_EDIT_COPY = 110
        ID_EDIT_FIND = 111; ID_EDIT_FIND_NEXT = 112
        ID_EDIT_FIND_PREVIOUS = 113; ID_EDIT_GOTO = 114
        ID_TAB_CLOSE = 130; ID_TAB_NEXT = 131; ID_TAB_PREVIOUS = 132
        ID_SHEET_NEXT = 133; ID_SHEET_PREVIOUS = 134
        ID_TAB_SELECT_FIRST = 141; ID_TAB_SELECT_LAST = 149
        ID_VIEW_THEME = 120; ID_VIEW_ZOOM_IN = 123; ID_VIEW_ZOOM_OUT = 124
        ID_VIEW_ZOOM_RESET = 125; ID_VIEW_SETTINGS = 126
    }
    foreach ($entry in $acceleratorCommandIds.GetEnumerator()) {
        $name = [regex]::Escape([string]$entry.Key)
        $value = [string]$entry.Value
        Assert-Matches -Text $resourceText `
            -Pattern "(?m)^\s*#define\s+$name\s+$value\s*$" `
            -Message "Resource command ID $($entry.Key) drifted."
        Assert-Matches -Text $nativeText `
            -Pattern "(?m)^\s*const\s+${name}:\s*u16\s*=\s*$value;\s*$" `
            -Message "Native command ID $($entry.Key) drifted."
    }
    Assert-Matches -Text $manifestText `
        -Pattern '(?s)name="LeanRows\.Desktop"\s+processorArchitecture="amd64"' `
        -Message 'The x64 application manifest definition identity is not explicitly amd64.'

    $forbiddenConsoleCalls = New-Object 'System.Collections.Generic.List[string]'
    foreach ($source in Get-ChildItem `
            -LiteralPath (Join-Path $repositoryRoot 'crates') `
            -Recurse -Filter '*.rs' -File) {
        $sourceText = [System.IO.File]::ReadAllText($source.FullName)
        if ($sourceText -match '(?i)\b(?:AttachConsole|AllocConsole)\s*\(') {
            $forbiddenConsoleCalls.Add($source.FullName)
        }
    }
    Assert-True -Condition ($forbiddenConsoleCalls.Count -eq 0) `
        -Message ("Release code must not attach or allocate a console:`n" +
            ($forbiddenConsoleCalls -join "`n"))
}

function Test-WorkflowContract {
    $workflowPath = Join-Path $repositoryRoot '.github/workflows/windows.yml'
    $workflow = [System.IO.File]::ReadAllText($workflowPath)
    $workspaceVersion = [string](& (Join-Path $PSScriptRoot 'Get-WorkspaceVersion.ps1'))
    $releaseNotesPattern = '--notes-file \./docs/releases/v' +
        [regex]::Escape($workspaceVersion) + '\.md'
    Assert-True -Condition (-not $workflow.Contains("`t")) `
        -Message 'GitHub workflow must not contain tab indentation.'

    # The first line of the notes becomes the title of the GitHub release.
    $titleVersion = [regex]::Escape($workspaceVersion)
    $notesPath = Join-Path $repositoryRoot "docs/releases/v$workspaceVersion.md"
    $notesTitle = [string]([System.IO.File]::ReadAllLines($notesPath)[0])
    Assert-Matches -Text $notesTitle -Pattern "^# LeanRows ${titleVersion}: \S" `
        -Message "docs/releases/v$workspaceVersion.md must start with '# LeanRows ${workspaceVersion}: <what changed>'."

    $requirements = [ordered]@{
        'Release title from the notes' = ('docs/releases/v' + $titleVersion + '\.md -TotalCount 1')
        'Release title argument' = '--title \$title'
        'Pinned Rust 1.97.1' = 'rustup toolchain install 1\.97\.1'
        'Locked fetch' = 'cargo \+1\.97\.1 fetch --locked'
        'Formatting gate' = 'cargo \+1\.97\.1 fmt --all -- --check'
        'Workspace tests' = 'cargo \+1\.97\.1 test --workspace --all-targets --locked'
        'Strict Clippy' = 'cargo \+1\.97\.1 clippy --workspace --all-targets --locked -- -D warnings'
        'Site validation' = 'node \./site/validate\.mjs'
        'Release app and spike build' = 'cargo \+1\.97\.1 build --release --locked -p leanrows-app -p leanrows-spike'
        'Redirected native smoke test' = 'Invoke-LeanRowsShellSmoke\.ps1'
        'Interface language smoke' = 'Test-LeanRowsLanguages\.ps1'
        'Update check against a local server' = 'Test-LeanRowsUpdateCheck\.ps1'
        'Reduced CI QA harness' = 'Invoke-LeanRowsReleaseQa\.ps1'
        'Reduced CI QA scale disclosure' = '-SkipSparseScaleFixtures'
        'Reduced CI QA seek bound' = '-RandomSeekRuns 12'
        'Reduced CI QA evidence root' = '-EvidenceDirectory \./artifacts/ci-qa'
        'Separate CI QA artifact' = 'name: leanrows-ci-qa-evidence'
        'Packaging command' = 'Package-Windows\.ps1'
        'Tag-only release' = "if: startsWith\(github\.ref, 'refs/tags/v'\)"
        'Existing tag verification' = '--verify-tag'
        'GitHub release command' = 'gh release create'
        'Release notes file' = $releaseNotesPattern
        'Checksum upload' = 'artifacts/\*\.sha256'
        'Unsigned artifact disclosure' = 'Upload the unsigned portable package'
        'Attestation identity permission' = '(?s)github-release:.*?id-token: write.*?deploy-pages:'
        'Attestation store permission' = '(?s)github-release:.*?attestations: write.*?deploy-pages:'
        'Provenance attested before publishing' = '(?s)actions/attest-build-provenance@[0-9a-f]{40}.*?subject-path: artifacts/\*\.zip.*?gh release create'
        'Pages waits for release' = '(?s)deploy-pages:.*needs: github-release'
        'Pages deployment' = 'actions/deploy-pages@368f82528645a54fb793d4d04e342629a3f51346'
    }
    foreach ($requirement in $requirements.GetEnumerator()) {
        Assert-Matches -Text $workflow -Pattern $requirement.Value `
            -Message "Workflow contract missing: $($requirement.Key)"
    }

    # linux.yml builds the Debian package and the AppImage on the tag, checks
    # the files, and adds them to the release windows.yml publishes, as
    # macos.yml does.
    $linuxWorkflow = [System.IO.File]::ReadAllText(
        (Join-Path $repositoryRoot '.github/workflows/linux.yml'))
    $linuxTriggers = [regex]::Match($linuxWorkflow, '(?ms)^on:\r?\n(?<body>.*?)(?=^\S)').Groups['body'].Value
    Assert-Matches -Text $linuxTriggers -Pattern '(?m)^    tags:\r?\n      - "v\*"' `
        -Message 'linux.yml must build v* tags.'
    $linuxJobs = @{}
    foreach ($job in [regex]::Matches(
            $linuxWorkflow,
            '(?ms)^  (?<name>[a-z][a-z0-9-]*):\r?\n(?<body>.*?)(?=^  [a-z][a-z0-9-]*:\r?\n|\z)')) {
        $linuxJobs[$job.Groups['name'].Value] = $job.Groups['body'].Value
    }
    $tagGate = "if: startsWith(github.ref, 'refs/tags/v')"
    $releaseSet = 'pwsh -NoProfile -File ./scripts/Test-ReleaseEngineering.ps1 -ReleaseDirectory ./artifacts'
    foreach ($name in @('appimage-lifecycle', 'release-set', 'github-release')) {
        Assert-True -Condition $linuxJobs.ContainsKey($name) `
            -Message "linux.yml is missing the $name job."
    }
    foreach ($contract in @(
        $tagGate,
        'needs: [deb, deb-lifecycle, appimage-lifecycle]',
        'contents: read',
        'name: leanrows-linux-deb',
        $releaseSet
    )) {
        Assert-True -Condition $linuxJobs['release-set'].Contains($contract) `
            -Message "The Linux release set job is missing: $contract"
    }
    Assert-True -Condition (-not $linuxJobs['release-set'].Contains('write')) `
        -Message 'The Linux release set job must not have write permissions.'
    Assert-Matches -Text $linuxJobs['deb'] `
        -Pattern ('(?s)bash scripts/fetch-runtime-sources\.sh deb ' +
            '.*?' + [regex]::Escape('pwsh -NoProfile -File ./scripts/Test-ReleaseEngineering.ps1 -ReleaseDirectory ./deb') +
            '.*?- name: Upload the package') `
        -Message 'The Linux package job must fetch the runtime source into deb/, check the release set there, then upload it.'
    # The pinned source list names at least one asset; the function asserts it.
    [void](Get-RuntimeSourceAssets)
    foreach ($contract in @(
        $tagGate,
        'needs: release-set',
        'contents: write',
        'id-token: write',
        'attestations: write',
        'name: leanrows-linux-deb',
        'gh release view "${{ github.ref_name }}"',
        'artifacts/*.deb artifacts/*.deb.sha256 artifacts/*.AppImage artifacts/*.AppImage.sha256 artifacts/runtime-source-*'
    )) {
        Assert-True -Condition $linuxJobs['github-release'].Contains($contract) `
            -Message "The Linux release job is missing: $contract"
    }
    Assert-Matches -Text $linuxJobs['github-release'] `
        -Pattern ('(?s)' + [regex]::Escape($releaseSet) +
            '.*?actions/attest-build-provenance@[0-9a-f]{40}.*?subject-path: \|\r?\n\s+artifacts/\*\.deb\r?\n\s+artifacts/\*\.AppImage\s' +
            '.*?gh release view.*?gh release upload') `
        -Message 'The Linux release job must check the files, attest the .deb and the AppImage, wait for the release, then upload.'

    # The Linux and macOS release jobs replace files already attached, so a
    # re-run after an upload that stopped part way does not fail on them.
    foreach ($file in @('linux.yml', 'macos.yml')) {
        $text = [System.IO.File]::ReadAllText((Join-Path $repositoryRoot ".github/workflows/$file"))
        $uploads = [regex]::Matches($text, '(?m)^\s*gh release upload .*$')
        Assert-True -Condition ($uploads.Count -eq 1) `
            -Message "$file must have one gh release upload, not $($uploads.Count)."
        Assert-True -Condition ($uploads[0].Value -match ' --clobber( |$)') `
            -Message "$file uploads to the release without --clobber, so a re-run after a partial upload fails."
    }

    $shellSmokeStep = [regex]::Match(
        $workflow,
        '(?ms)^[ ]{6}- name: Smoke-test native control creation\r?\n(?<body>.*?)(?=^[ ]{6}- name:|\z)'
    )
    Assert-True -Condition $shellSmokeStep.Success `
        -Message 'Redirected native shell smoke step was not found.'
    foreach ($shellSmokeContract in @(
        'Invoke-LeanRowsShellSmoke.ps1',
        '-BinaryPath ./target/release/leanrows.exe'
    )) {
        Assert-True -Condition $shellSmokeStep.Value.Contains($shellSmokeContract) `
            -Message "Native shell smoke step is missing: $shellSmokeContract"
    }
    Assert-True -Condition (-not $shellSmokeStep.Value.Contains('leanrows.exe --smoke-test')) `
        -Message 'A GUI-subsystem executable must not be invoked directly for CI smoke verification.'

    $workflowDirectory = Join-Path $repositoryRoot '.github/workflows'
    foreach ($workflowFile in Get-ChildItem -LiteralPath $workflowDirectory -Filter '*.yml' -File) {
        $workflowText = [System.IO.File]::ReadAllText($workflowFile.FullName)
        foreach ($action in [regex]::Matches(
                $workflowText,
                '(?m)^\s*uses:\s*(?<name>[^@\s]+)@(?<ref>[^\s#]+)')) {
            Assert-True -Condition ($action.Groups['ref'].Value -match '^[0-9a-f]{40}$') `
                -Message "Workflow action is not pinned in $($workflowFile.Name): $($action.Value.Trim())"
        }
    }

    $qaRunStep = [regex]::Match(
        $workflow,
        '(?ms)^[ ]{6}- name: Run reduced fail-closed CI QA\r?\n(?<body>.*?)(?=^[ ]{6}- name:|\z)'
    )
    Assert-True -Condition $qaRunStep.Success `
        -Message 'Reduced CI QA step was not found as a distinct workflow step.'
    foreach ($qaArgument in @(
        '-BinaryPath ./target/release/leanrows.exe',
        '-SpikeBinaryPath ./target/release/leanrows-spike.exe',
        '-EvidenceDirectory ./artifacts/ci-qa',
        '-RandomSeekRuns 12',
        '-SkipSparseScaleFixtures'
    )) {
        Assert-True -Condition $qaRunStep.Value.Contains($qaArgument) `
            -Message "Reduced CI QA step is missing the explicit argument: $qaArgument"
    }
    Assert-True -Condition (-not $qaRunStep.Value.Contains('continue-on-error')) `
        -Message 'Reduced CI QA must require a passing process exit code.'

    $qaReceiptStep = [regex]::Match(
        $workflow,
        '(?ms)^[ ]{6}- name: Require reduced CI QA evidence\r?\n(?<body>.*?)(?=^[ ]{6}- name:|\z)'
    )
    Assert-True -Condition $qaReceiptStep.Success `
        -Message 'Reduced CI QA must have a distinct fail-closed receipt check.'
    Assert-True -Condition $qaReceiptStep.Value.Contains(
        './artifacts/ci-qa/qa-receipt.json') `
        -Message 'Reduced CI QA receipt check does not require qa-receipt.json.'
    Assert-True -Condition (-not $qaReceiptStep.Value.Contains('continue-on-error')) `
        -Message 'Reduced CI QA receipt validation must fail closed.'

    $qaUploadStep = [regex]::Match(
        $workflow,
        '(?ms)^[ ]{6}- name: Upload reduced CI QA evidence\r?\n(?<body>.*?)(?=^[ ]{6}- name:|\z)'
    )
    Assert-True -Condition $qaUploadStep.Success `
        -Message 'Reduced CI QA evidence must use its own upload step.'
    foreach ($qaUploadContract in @(
        'if: ${{ always() && hashFiles(''artifacts/ci-qa/**'') != '''' }}',
        'uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9',
        'name: leanrows-ci-qa-evidence',
        'path: artifacts/ci-qa/',
        'if-no-files-found: error',
        'retention-days: 14'
    )) {
        Assert-True -Condition $qaUploadStep.Value.Contains($qaUploadContract) `
            -Message "Reduced CI QA upload is missing: $qaUploadContract"
    }

    $releaseUploadStep = [regex]::Match(
        $workflow,
        '(?ms)^[ ]{6}- name: Upload the unsigned portable package\r?\n(?<body>.*?)(?=^[ ]{6}- name:|\z)'
    )
    Assert-True -Condition $releaseUploadStep.Success `
        -Message 'Portable release upload step was not found.'
    Assert-True -Condition $releaseUploadStep.Value.Contains('artifacts/*.zip') `
        -Message 'Portable release upload must include the top-level ZIP.'
    Assert-True -Condition $releaseUploadStep.Value.Contains('artifacts/*.sha256') `
        -Message 'Portable release upload must include the top-level checksum.'
    Assert-True -Condition (-not $releaseUploadStep.Value.Contains('ci-qa')) `
        -Message 'CI QA evidence must not contaminate the exact portable release artifact set.'

    Assert-True -Condition $releaseUploadStep.Value.Contains(
        "if: `${{ steps.signpath.outcome != 'success' }}") `
        -Message 'The unsigned package upload must run only when SignPath did not sign.'

    $signingGuard = "if: `${{ vars.SIGNPATH_ORGANIZATION_ID != '' && startsWith(github.ref, 'refs/tags/v') }}"
    $exeUploadStep = [regex]::Match(
        $workflow,
        '(?ms)^[ ]{6}- name: Upload the executable for SignPath signing\r?\n(?<body>.*?)(?=^[ ]{6}- name:|\z)'
    )
    Assert-True -Condition $exeUploadStep.Success `
        -Message 'The SignPath executable upload step was not found.'
    foreach ($contract in @(
        'id: upload-unsigned-exe',
        $signingGuard,
        'uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9',
        'path: target/release/leanrows.exe'
    )) {
        Assert-True -Condition $exeUploadStep.Value.Contains($contract) `
            -Message "SignPath executable upload is missing: $contract"
    }

    $signStep = [regex]::Match(
        $workflow,
        '(?ms)^[ ]{6}- name: Submit the executable to SignPath\r?\n(?<body>.*?)(?=^[ ]{6}- name:|\z)'
    )
    Assert-True -Condition $signStep.Success `
        -Message 'The SignPath signing step was not found.'
    foreach ($contract in @(
        'id: signpath',
        $signingGuard,
        'uses: signpath/github-action-submit-signing-request@',
        'api-token: ${{ secrets.SIGNPATH_API_TOKEN }}',
        'organization-id: ${{ vars.SIGNPATH_ORGANIZATION_ID }}',
        'project-slug: leanrows',
        'signing-policy-slug: release-signing',
        'github-artifact-id: ${{ steps.upload-unsigned-exe.outputs.artifact-id }}',
        'wait-for-completion: true',
        'output-artifact-directory: artifacts/signed'
    )) {
        Assert-True -Condition $signStep.Value.Contains($contract) `
            -Message "SignPath signing step is missing: $contract"
    }

    $signedUploadStep = [regex]::Match(
        $workflow,
        '(?ms)^[ ]{6}- name: Upload the signed portable package\r?\n(?<body>.*?)(?=^[ ]{6}- name:|\z)'
    )
    Assert-True -Condition $signedUploadStep.Success `
        -Message 'The signed package upload step was not found.'
    Assert-True -Condition $signedUploadStep.Value.Contains(
        "if: `${{ steps.signpath.outcome == 'success' }}") `
        -Message 'The signed package upload must run only when SignPath signed.'
    Assert-True -Condition $signedUploadStep.Value.Contains('name: leanrows-windows-x64') `
        -Message 'The signed package must use the artifact name the release job downloads.'

    $packageStep = [regex]::Match(
        $workflow,
        '(?ms)^[ ]{6}- name: Create the portable release artifact\r?\n(?<body>.*?)(?=^[ ]{6}- name:|\z)'
    )
    Assert-True -Condition ($packageStep.Success -and
        $packageStep.Value.Contains('-BinaryPath ./artifacts/signed/leanrows.exe') -and
        $packageStep.Value.Contains('-Signed') -and
        $packageStep.Value.Contains('-BinaryPath ./target/release/leanrows.exe')) `
        -Message 'Packaging must use the SignPath executable when signed and the build output otherwise.'

    $artifactConfigurationPath = Join-Path $repositoryRoot '.signpath/artifact-configuration.xml'
    Assert-True -Condition ([System.IO.File]::Exists($artifactConfigurationPath)) `
        -Message 'The SignPath artifact configuration is missing.'
    [xml]$artifactConfiguration = [System.IO.File]::ReadAllText($artifactConfigurationPath)
    $namespace = [System.Xml.XmlNamespaceManager]::new($artifactConfiguration.NameTable)
    $namespace.AddNamespace('sp', 'http://signpath.io/artifact-configuration/v1')
    $signedExe = $artifactConfiguration.SelectSingleNode(
        '/sp:artifact-configuration/sp:zip-file/sp:pe-file[@path="leanrows.exe"]/sp:authenticode-sign',
        $namespace)
    Assert-True -Condition ($null -ne $signedExe) `
        -Message 'The SignPath artifact configuration must Authenticode-sign leanrows.exe inside the artifact ZIP.'
}

function Test-StorePackageContract {
    $config = Import-PowerShellDataFile -LiteralPath (Join-Path $repositoryRoot 'store/msix/app.psd1')
    Assert-True -Condition ($config.StoreDisplayName -ceq 'LeanRows CSV Viewer') `
        -Message ("Store display name must be the reserved name 'LeanRows CSV Viewer', found '{0}'." -f $config.StoreDisplayName)

    $templatePath = Join-Path $repositoryRoot 'store/msix/AppxManifest.template.xml'
    [xml]$template = [System.IO.File]::ReadAllText($templatePath)
    $package = $template.Package
    $application = $package.Applications.Application
    $visual = $application.VisualElements
    Assert-True -Condition ($package.Properties.DisplayName -ceq $config.StoreDisplayName) `
        -Message ("Manifest Properties/DisplayName is '{0}', expected '{1}'." -f $package.Properties.DisplayName, $config.StoreDisplayName)
    Assert-True -Condition ($visual.DisplayName -ceq $config.StoreDisplayName) `
        -Message ("Manifest VisualElements DisplayName is '{0}', expected '{1}'." -f $visual.DisplayName, $config.StoreDisplayName)

    # Only the listed name changes: identity, app id and executable stay.
    Assert-True -Condition ($package.Identity.Name -ceq '{{IDENTITY_NAME}}') `
        -Message 'Manifest Identity Name must stay the Partner Center value from MSIX_IDENTITY_NAME.'
    Assert-True -Condition ($application.Id -ceq $config.AppId -and $config.AppId -ceq 'LeanRows') `
        -Message 'Manifest Application Id must stay LeanRows.'
    Assert-True -Condition ($application.Executable -ceq $config.Executable -and $config.Executable -ceq 'leanrows.exe') `
        -Message 'Manifest Executable must stay leanrows.exe.'
}

function Test-ChecksumArtifact {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Directory,

        [switch]$Signed
    )

    $artifactRoot = [System.IO.Path]::GetFullPath($Directory)
    $zipFiles = @(Get-ChildItem -LiteralPath $artifactRoot -Filter '*.zip' -File)
    $checksumFiles = @(Get-ChildItem -LiteralPath $artifactRoot -Filter '*.sha256' -File)
    Assert-True -Condition ($zipFiles.Count -eq 1) `
        -Message 'Artifact directory must contain exactly one ZIP.'
    Assert-True -Condition ($checksumFiles.Count -eq 1) `
        -Message 'Artifact directory must contain exactly one checksum file.'
    if ($Signed) {
        Assert-Matches -Text $zipFiles[0].Name `
            -Pattern '^LeanRows-v.+-windows-x64\.zip$' `
            -Message 'Signed portable ZIP name must not carry the unsigned suffix.'
        Assert-True -Condition (-not $zipFiles[0].Name.Contains('-unsigned')) `
            -Message 'Signed portable ZIP name must not carry the unsigned suffix.'
    }
    else {
        Assert-Matches -Text $zipFiles[0].Name `
            -Pattern '^LeanRows-v.+-windows-x64-unsigned\.zip$' `
            -Message 'Portable ZIP name must disclose unsigned status.'
    }

    $line = [System.IO.File]::ReadAllText($checksumFiles[0].FullName).Trim()
    $match = [regex]::Match($line, '^(?<hash>[0-9a-f]{64})  (?<file>[^\\/]+\.zip)$')
    Assert-True -Condition $match.Success -Message 'Checksum file format is invalid.'
    Assert-True -Condition ($match.Groups['file'].Value -eq $zipFiles[0].Name) `
        -Message 'Checksum file names a different ZIP.'
    $actualHash = (Get-FileHash -LiteralPath $zipFiles[0].FullName -Algorithm SHA256).Hash
    Assert-True -Condition ($actualHash -eq $match.Groups['hash'].Value) `
        -Message 'Portable ZIP does not match its SHA-256 file.'
}

# The AppImage runtime's source assets and their SHA-256, from the archive
# and bundle lines of packaging/appimage/runtime-sources.txt.
function Get-RuntimeSourceAssets {
    $path = Join-Path $repositoryRoot 'packaging/appimage/runtime-sources.txt'
    Assert-True -Condition ([System.IO.File]::Exists($path)) `
        -Message 'packaging/appimage/runtime-sources.txt is missing.'
    $assets = [ordered]@{}
    foreach ($line in [System.IO.File]::ReadAllLines($path)) {
        $match = [regex]::Match($line, '^(archive|bundle) (?<name>runtime-source-[^ /\\]+) (?<hash>[0-9a-f]{64})( |$)')
        if ($match.Success) {
            $assets[$match.Groups['name'].Value] = $match.Groups['hash'].Value
        }
    }
    Assert-True -Condition ($assets.Count -gt 0) `
        -Message 'packaging/appimage/runtime-sources.txt names no runtime source asset.'
    return $assets
}

function Test-LinuxReleaseSet {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Directory,

        [Parameter(Mandatory = $true)]
        [string]$Version,

        # The runtime source assets and their SHA-256; the pinned ones by
        # default.
        [System.Collections.IDictionary]$Sources
    )

    if ($null -eq $Sources) {
        $Sources = Get-RuntimeSourceAssets
    }
    $root = [System.IO.Path]::GetFullPath($Directory)
    $names = @(Get-ChildItem -LiteralPath $root -File | ForEach-Object { $_.Name })

    # Each package and the checksum file that names it.
    $packages = [ordered]@{
        "LeanRows-v$Version-linux-x86_64-preview.deb" = "LeanRows-v$Version-linux-x86_64-preview.deb.sha256"
        "LeanRows-v$Version-linux-x86_64-preview.AppImage" = "LeanRows-v$Version-linux-x86_64-preview.AppImage.sha256"
    }
    foreach ($package in $packages.GetEnumerator()) {
        Assert-True -Condition ($names -ccontains $package.Key) `
            -Message "The release is missing $($package.Key)."
        Assert-True -Condition ($names -ccontains $package.Value) `
            -Message "The release is missing $($package.Value)."
        $line = [System.IO.File]::ReadAllText((Join-Path $root $package.Value)).Trim()
        $match = [regex]::Match($line, '^(?<hash>[0-9a-f]{64})  (?<file>[^\\/\r\n]+)$')
        Assert-True -Condition ($match.Success -and $match.Groups['file'].Value -ceq $package.Key) `
            -Message "$($package.Value) does not name $($package.Key)."
        $actualHash = (Get-FileHash -LiteralPath (Join-Path $root $package.Key) -Algorithm SHA256).Hash
        Assert-True -Condition ($actualHash -eq $match.Groups['hash'].Value) `
            -Message "$($package.Key) does not match $($package.Value)."
    }

    # The AppImage runtime's corresponding source, each at its pinned digest.
    foreach ($source in $Sources.GetEnumerator()) {
        Assert-True -Condition ($names -ccontains $source.Key) `
            -Message "The release is missing $($source.Key)."
        $actualHash = (Get-FileHash -LiteralPath (Join-Path $root $source.Key) -Algorithm SHA256).Hash
        Assert-True -Condition ($actualHash -eq $source.Value) `
            -Message "$($source.Key) is not the pinned runtime source."
    }

    $expected = @($packages.Keys) + @($packages.Values) + @($Sources.Keys)
    $extra = @($names | Where-Object { $expected -cnotcontains $_ } | Sort-Object)
    Assert-True -Condition ($extra.Count -eq 0) `
        -Message "The release folder holds files linux.yml does not attach: $($extra -join ', ')."
}

# From the first release after 0.8.0, the one that adds the Linux packages,
# the release notes, the README and the site name the AppImage.
function Test-LinuxReleaseDocs {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Root,

        [Parameter(Mandatory = $true)]
        [string]$Version
    )

    if ([version]$Version -le [version]'0.8.0') {
        return
    }
    foreach ($file in @("docs/releases/v$Version.md", 'README.md', 'site/index.html')) {
        $path = Join-Path $Root $file
        Assert-True -Condition ([System.IO.File]::Exists($path)) `
            -Message "$file is missing."
        Assert-True -Condition ([System.IO.File]::ReadAllText($path).Contains('AppImage')) `
            -Message "$file does not name the AppImage."
    }
}

# The documentation check on folders built here, at 0.8.0, 0.8.1 and 0.9.0.
function Test-LinuxReleaseDocsCases {
    $temporaryRoot = Join-Path ([System.IO.Path]::GetTempPath()) "leanrows-release-docs-$([guid]::NewGuid().ToString('N'))"

    function New-DocsFolder {
        param([string]$Name, [string]$Version, [string]$Text)
        $folder = Join-Path $temporaryRoot $Name
        foreach ($file in @("docs/releases/v$Version.md", 'README.md', 'site/index.html')) {
            $path = Join-Path $folder $file
            [System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($path)) | Out-Null
            [System.IO.File]::WriteAllText($path, $Text)
        }
        return $folder
    }

    function Get-DocsFailure {
        param([string]$Folder, [string]$Version)
        try {
            Test-LinuxReleaseDocs -Root $Folder -Version $Version
            return ''
        }
        catch {
            return [string]$_.Exception.Message
        }
    }

    try {
        $named = 'Download the .deb or the AppImage.'
        $cases = [ordered]@{
            '0.8.0 without the AppImage' = @{ Version = '0.8.0'; Text = 'Windows only.'; Expected = '' }
            '0.9.0 naming the AppImage' = @{ Version = '0.9.0'; Text = $named; Expected = '' }
            '0.8.1 without the AppImage' = @{
                Version = '0.8.1'; Text = 'Windows only.'
                Expected = 'docs/releases/v0.8.1.md does not name the AppImage.'
            }
            '0.9.0 notes without the AppImage' = @{
                Version = '0.9.0'; Text = $named
                Break = { param($f) [System.IO.File]::WriteAllText((Join-Path $f 'docs/releases/v0.9.0.md'), 'Linux packages.') }
                Expected = 'docs/releases/v0.9.0.md does not name the AppImage.'
            }
            '0.9.0 README without the AppImage' = @{
                Version = '0.9.0'; Text = $named
                Break = { param($f) [System.IO.File]::WriteAllText((Join-Path $f 'README.md'), 'Linux packages.') }
                Expected = 'README.md does not name the AppImage.'
            }
            '0.9.0 site without the AppImage' = @{
                Version = '0.9.0'; Text = $named
                Break = { param($f) [System.IO.File]::WriteAllText((Join-Path $f 'site/index.html'), 'Linux packages.') }
                Expected = 'site/index.html does not name the AppImage.'
            }
            '0.9.0 without notes' = @{
                Version = '0.9.0'; Text = $named
                Break = { param($f) Remove-Item -LiteralPath (Join-Path $f 'docs/releases/v0.9.0.md') }
                Expected = 'docs/releases/v0.9.0.md is missing.'
            }
        }
        foreach ($case in $cases.GetEnumerator()) {
            $folder = New-DocsFolder -Name ($case.Key -replace '[^A-Za-z0-9]', '-') `
                -Version $case.Value.Version -Text $case.Value.Text
            if ($case.Value.ContainsKey('Break')) {
                & $case.Value.Break $folder
            }
            $failure = Get-DocsFailure -Folder $folder -Version $case.Value.Version
            if ($case.Value.Expected -eq '') {
                Assert-True -Condition ($failure -eq '') `
                    -Message "Linux release docs case '$($case.Key)' should pass; it gave '$failure'."
            }
            else {
                Assert-True -Condition ($failure -eq $case.Value.Expected) `
                    -Message "Linux release docs case '$($case.Key)' should fail with '$($case.Value.Expected)'; it gave '$failure'."
            }
        }
    }
    finally {
        if ([System.IO.Directory]::Exists($temporaryRoot)) {
            Remove-Item -LiteralPath $temporaryRoot -Recurse -Force
        }
    }
}

# The Linux set check on folders built here: the right set passes, and each
# broken set fails with its own message.
function Test-LinuxReleaseSetCases {
    $version = [string](& (Join-Path $PSScriptRoot 'Get-WorkspaceVersion.ps1'))
    $deb = "LeanRows-v$version-linux-x86_64-preview.deb"
    $appImage = "LeanRows-v$version-linux-x86_64-preview.AppImage"
    $temporaryRoot = Join-Path ([System.IO.Path]::GetTempPath()) "leanrows-release-set-$([guid]::NewGuid().ToString('N'))"
    # Stand-ins for the runtime source assets, with the digests of their
    # stand-in contents.
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $sources = [ordered]@{}
    foreach ($source in @('runtime-source-one.tar.gz', 'runtime-source-two.tar')) {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes("contents of $source")
        $sources[$source] = ([System.BitConverter]::ToString($sha.ComputeHash($bytes)) -replace '-', '').ToLowerInvariant()
    }

    function New-ReleaseFolder {
        param([string]$Name)
        $folder = Join-Path $temporaryRoot $Name
        [System.IO.Directory]::CreateDirectory($folder) | Out-Null
        foreach ($package in @($deb, $appImage)) {
            $path = Join-Path $folder $package
            [System.IO.File]::WriteAllText($path, "contents of $package")
            $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
            [System.IO.File]::WriteAllText((Join-Path $folder "$package.sha256"), "$hash  $package`n")
        }
        foreach ($source in $sources.Keys) {
            [System.IO.File]::WriteAllText((Join-Path $folder $source), "contents of $source")
        }
        return $folder
    }

    function Get-SetFailure {
        param([string]$Folder)
        try {
            Test-LinuxReleaseSet -Directory $Folder -Version $version -Sources $sources
            return ''
        }
        catch {
            return [string]$_.Exception.Message
        }
    }

    try {
        $failure = Get-SetFailure -Folder (New-ReleaseFolder -Name 'complete')
        Assert-True -Condition ($failure -eq '') `
            -Message "Linux release set check refused a complete set: $failure"

        $cases = [ordered]@{
            'missing .deb' = @{
                Break = { param($f) Remove-Item -LiteralPath (Join-Path $f $deb) }
                Expected = "The release is missing $deb."
            }
            'missing .deb checksum' = @{
                Break = { param($f) Remove-Item -LiteralPath (Join-Path $f "$deb.sha256") }
                Expected = "The release is missing $deb.sha256."
            }
            '.deb of another version' = @{
                Break = {
                    param($f)
                    Rename-Item -LiteralPath (Join-Path $f $deb) -NewName 'LeanRows-v0.0.1-linux-x86_64-preview.deb'
                }
                Expected = "The release is missing $deb."
            }
            '.deb changed after its checksum' = @{
                Break = { param($f) [System.IO.File]::AppendAllText((Join-Path $f $deb), 'changed') }
                Expected = "$deb does not match $deb.sha256."
            }
            'missing AppImage' = @{
                Break = { param($f) Remove-Item -LiteralPath (Join-Path $f $appImage) }
                Expected = "The release is missing $appImage."
            }
            'missing AppImage checksum' = @{
                Break = { param($f) Remove-Item -LiteralPath (Join-Path $f "$appImage.sha256") }
                Expected = "The release is missing $appImage.sha256."
            }
            'AppImage changed after its checksum' = @{
                Break = { param($f) [System.IO.File]::AppendAllText((Join-Path $f $appImage), 'changed') }
                Expected = "$appImage does not match $appImage.sha256."
            }
            'AppImage checksum names the .deb' = @{
                Break = {
                    param($f)
                    Copy-Item -LiteralPath (Join-Path $f "$deb.sha256") -Destination (Join-Path $f "$appImage.sha256") -Force
                }
                Expected = "$appImage.sha256 does not name $appImage."
            }
            'checksum names another file' = @{
                Break = {
                    param($f)
                    $path = Join-Path $f "$deb.sha256"
                    $text = [System.IO.File]::ReadAllText($path)
                    [System.IO.File]::WriteAllText($path, $text.Replace("  $deb", '  leanrows.deb'))
                }
                Expected = "$deb.sha256 does not name $deb."
            }
            'extra file' = @{
                Break = { param($f) [System.IO.File]::WriteAllText((Join-Path $f 'qa-receipt.json'), '{}') }
                Expected = 'The release folder holds files linux.yml does not attach: qa-receipt.json.'
            }
            'missing runtime source' = @{
                Break = { param($f) Remove-Item -LiteralPath (Join-Path $f 'runtime-source-two.tar') }
                Expected = 'The release is missing runtime-source-two.tar.'
            }
            'runtime source changed' = @{
                Break = { param($f) [System.IO.File]::AppendAllText((Join-Path $f 'runtime-source-one.tar.gz'), 'changed') }
                Expected = 'runtime-source-one.tar.gz is not the pinned runtime source.'
            }
        }
        foreach ($case in $cases.GetEnumerator()) {
            $folder = New-ReleaseFolder -Name ($case.Key -replace '[^A-Za-z0-9]', '-')
            & $case.Value.Break $folder
            $failure = Get-SetFailure -Folder $folder
            Assert-True -Condition ($failure.StartsWith($case.Value.Expected)) `
                -Message "Linux release set case '$($case.Key)' should fail with '$($case.Value.Expected)'; it gave '$failure'."
        }
    }
    finally {
        if ([System.IO.Directory]::Exists($temporaryRoot)) {
            Remove-Item -LiteralPath $temporaryRoot -Recurse -Force
        }
    }
}

function Find-WindowsSdkTool {
    param([Parameter(Mandatory = $true)][string]$Name)

    $command = Get-Command $Name -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($null -ne $command -and -not [string]::IsNullOrWhiteSpace([string]$command.Source)) {
        return [string]$command.Source
    }
    $programFilesX86 = [Environment]::GetEnvironmentVariable('ProgramFiles(x86)')
    if ([string]::IsNullOrWhiteSpace($programFilesX86)) {
        return $null
    }
    $binRoot = Join-Path $programFilesX86 'Windows Kits\10\bin'
    if (-not [System.IO.Directory]::Exists($binRoot)) {
        return $null
    }
    @(
        Get-ChildItem -LiteralPath $binRoot -Directory |
            Sort-Object Name -Descending |
            ForEach-Object { Join-Path $_.FullName "x64\$Name" } |
            Where-Object { [System.IO.File]::Exists($_) }
    ) | Select-Object -First 1
}

function Test-WindowsBinaryMetadata {
    param(
        [Parameter(Mandatory = $true)]
        [string]$ApplicationBinary
    )

    $binary = [System.IO.Path]::GetFullPath($ApplicationBinary)
    Assert-True -Condition ([System.IO.File]::Exists($binary)) `
        -Message "Windows metadata test binary does not exist: $binary"
    $bytes = [System.IO.File]::ReadAllBytes($binary)
    Assert-True -Condition ($bytes.Length -ge 256) `
        -Message 'Windows application is too small to contain a valid PE header.'
    Assert-True -Condition ([BitConverter]::ToUInt16($bytes, 0) -eq 0x5A4D) `
        -Message 'Windows application is missing the MZ signature.'
    $peOffset = [BitConverter]::ToInt32($bytes, 0x3C)
    Assert-True -Condition ($peOffset -ge 0 -and $peOffset -le ($bytes.Length - 96)) `
        -Message 'Windows application contains an invalid PE header offset.'
    Assert-True -Condition ([BitConverter]::ToUInt32($bytes, $peOffset) -eq 0x00004550) `
        -Message 'Windows application is missing the PE signature.'
    Assert-True -Condition ([BitConverter]::ToUInt16($bytes, $peOffset + 4) -eq 0x8664) `
        -Message 'Windows application is not an x64 PE image.'
    $optionalOffset = $peOffset + 24
    Assert-True -Condition ([BitConverter]::ToUInt16($bytes, $optionalOffset) -eq 0x020B) `
        -Message 'Windows application is not a PE32+ image.'
    $subsystem = [BitConverter]::ToUInt16($bytes, $optionalOffset + 68)
    Assert-True -Condition ($subsystem -eq 2) `
        -Message "Windows application subsystem is $subsystem, expected GUI subsystem 2."

    $workspaceVersion = & (Join-Path $PSScriptRoot 'Get-WorkspaceVersion.ps1')
    $versionMatch = [regex]::Match(
        [string]$workspaceVersion,
        '^(?<major>[0-9]+)\.(?<minor>[0-9]+)\.(?<patch>[0-9]+)(?:[-+].*)?$'
    )
    Assert-True -Condition $versionMatch.Success `
        -Message "Workspace version is not supported for Windows VERSIONINFO: $workspaceVersion"
    $major = [int]$versionMatch.Groups['major'].Value
    $minor = [int]$versionMatch.Groups['minor'].Value
    $patch = [int]$versionMatch.Groups['patch'].Value
    $expectedVersion = "$major.$minor.$patch.0"
    $version = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($binary)
    foreach ($field in @(
        [pscustomobject]@{ Name = 'FileVersion'; Actual = $version.FileVersion; Expected = $expectedVersion },
        [pscustomobject]@{ Name = 'ProductVersion'; Actual = $version.ProductVersion; Expected = $expectedVersion },
        [pscustomobject]@{ Name = 'ProductName'; Actual = $version.ProductName; Expected = 'LeanRows' },
        [pscustomobject]@{ Name = 'FileDescription'; Actual = $version.FileDescription; Expected = 'LeanRows large row-file viewer' },
        [pscustomobject]@{ Name = 'OriginalFilename'; Actual = $version.OriginalFilename; Expected = 'leanrows.exe' },
        [pscustomobject]@{ Name = 'InternalName'; Actual = $version.InternalName; Expected = 'leanrows' },
        [pscustomobject]@{ Name = 'CompanyName'; Actual = $version.CompanyName; Expected = 'Abdulfatah Bahbouh' },
        [pscustomobject]@{ Name = 'LegalCopyright'; Actual = $version.LegalCopyright; Expected = 'Copyright (c) 2026 Abdulfatah Bahbouh' }
    )) {
        Assert-True -Condition ([string]$field.Actual -eq [string]$field.Expected) `
            -Message "$($field.Name) is '$($field.Actual)', expected '$($field.Expected)'."
    }
    Assert-True -Condition (
        $version.FileMajorPart -eq $major -and
        $version.FileMinorPart -eq $minor -and
        $version.FileBuildPart -eq $patch -and
        $version.FilePrivatePart -eq 0 -and
        $version.ProductMajorPart -eq $major -and
        $version.ProductMinorPart -eq $minor -and
        $version.ProductBuildPart -eq $patch -and
        $version.ProductPrivatePart -eq 0
    ) -Message 'Binary file/product numeric version parts do not match the workspace version.'
    Assert-True -Condition (-not $version.IsDebug) `
        -Message 'Release VERSIONINFO unexpectedly carries the debug flag.'

    $manifestTool = Find-WindowsSdkTool -Name 'mt.exe'
    Assert-True -Condition (-not [string]::IsNullOrWhiteSpace($manifestTool)) `
        -Message 'Windows SDK mt.exe was not found for embedded-manifest validation.'
    $manifestPath = Join-Path ([System.IO.Path]::GetTempPath()) `
        ("LeanRows-manifest-$PID-" + [guid]::NewGuid().ToString('N') + '.xml')
    try {
        & $manifestTool '-nologo' "-inputresource:$binary;#1" "-out:$manifestPath"
        Assert-True -Condition ($LASTEXITCODE -eq 0 -and [System.IO.File]::Exists($manifestPath)) `
            -Message 'mt.exe could not extract the embedded application manifest.'
        & $manifestTool '-nologo' '-manifest' $manifestPath '-validate_manifest'
        Assert-True -Condition ($LASTEXITCODE -eq 0) `
            -Message 'mt.exe rejected the embedded application manifest.'
        $manifestText = [System.IO.File]::ReadAllText($manifestPath)
        Assert-Matches -Text $manifestText `
            -Pattern ('version="' + [regex]::Escape($expectedVersion) + '"') `
            -Message "Embedded manifest identity version is not $expectedVersion."
        Assert-Matches -Text $manifestText -Pattern '>PerMonitorV2<' `
            -Message 'Embedded manifest lost PerMonitorV2 DPI awareness.'
    }
    finally {
        if ([System.IO.File]::Exists($manifestPath)) {
            Remove-Item -LiteralPath $manifestPath -Force
        }
    }
}

# The package's THIRD_PARTY_NOTICES.md is the repository's, byte for byte.
function Assert-SameNotices {
    param(
        [Parameter(Mandatory = $true)]
        [string]$PackageRoot
    )

    $packaged = Join-Path $PackageRoot 'THIRD_PARTY_NOTICES.md'
    $source = Join-Path $repositoryRoot 'THIRD_PARTY_NOTICES.md'
    Assert-True -Condition ([System.IO.File]::Exists($packaged) -and [System.IO.File]::Exists($source) -and
        (Get-FileHash -LiteralPath $packaged -Algorithm SHA256).Hash -eq
        (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash) `
        -Message 'The package THIRD_PARTY_NOTICES.md is not the repository THIRD_PARTY_NOTICES.md.'
}

function Test-SignedPackageContract {
    param(
        [Parameter(Mandatory = $true)]
        [string]$ApplicationBinary,

        [Parameter(Mandatory = $true)]
        [string]$TemporaryRoot
    )

    $version = & (Join-Path $PSScriptRoot 'Get-WorkspaceVersion.ps1')
    $packageScript = Join-Path $PSScriptRoot 'Package-Windows.ps1'

    $rejected = $false
    try {
        & $packageScript -BinaryPath $ApplicationBinary -Version $version `
            -OutputDirectory (Join-Path $TemporaryRoot 'signed-rejected') -Signed | Out-Null
    }
    catch {
        $rejected = $_.Exception.Message.Contains('expected a Valid signature')
    }
    Assert-True -Condition $rejected `
        -Message 'Signed packaging must reject an executable without a valid signature.'

    # The packaging contract does not depend on which executable carries the
    # signature, so the running PowerShell host stands in for a SignPath-signed
    # leanrows.exe. This exercises naming, payload, manifest, and installer
    # validation for the signed release path without a SignPath account.
    $standIn = [System.Diagnostics.Process]::GetCurrentProcess().MainModule.FileName
    $standInSignature = Get-AuthenticodeSignature -LiteralPath $standIn
    Assert-True -Condition ($standInSignature.Status -eq [System.Management.Automation.SignatureStatus]::Valid) `
        -Message "The signed-package stand-in '$standIn' is not validly signed ($($standInSignature.Status))."

    $signedDirectory = Join-Path $TemporaryRoot 'signed'
    $signed = & $packageScript -BinaryPath $standIn -Version $version `
        -OutputDirectory $signedDirectory -Signed
    Assert-True -Condition ([string]$signed.SigningStatus -eq 'signed') `
        -Message 'Signed packaging must report signed status.'
    Test-ChecksumArtifact -Directory $signedDirectory -Signed

    $extractDirectory = Join-Path $TemporaryRoot 'signed-extracted'
    [System.IO.Compression.ZipFile]::ExtractToDirectory($signed.ZipPath, $extractDirectory)
    $packageRoot = @(Get-ChildItem -LiteralPath $extractDirectory -Directory)
    Assert-True -Condition ($packageRoot.Count -eq 1 -and
        $packageRoot[0].Name -eq "LeanRows-v$version-windows-x64") `
        -Message 'Signed portable ZIP must contain one top-level directory without the unsigned suffix.'
    $expectedNames = @(
        'install.ps1',
        'leanrows.exe',
        'LICENSE.txt',
        'manifest.json',
        'THIRD_PARTY_NOTICES.md',
        'uninstall.ps1'
    )
    $actualNames = @(
        Get-ChildItem -LiteralPath $packageRoot[0].FullName -File |
            Select-Object -ExpandProperty Name |
            Sort-Object
    )
    Assert-True -Condition (($actualNames -join ',') -eq (($expectedNames | Sort-Object) -join ',')) `
        -Message "Signed portable package contains an unexpected file set: $($actualNames -join ', ')"
    Assert-SameNotices -PackageRoot $packageRoot[0].FullName
    $manifest = Get-Content -LiteralPath (Join-Path $packageRoot[0].FullName 'manifest.json') `
        -Raw | ConvertFrom-Json
    Assert-True -Condition ([string]$manifest.signing_status -eq 'signed') `
        -Message 'Signed package manifest must disclose signed status.'
    $validation = & (Join-Path $packageRoot[0].FullName 'install.ps1') -ValidateOnly
    Assert-True -Condition ([string]$validation -match '\(signed\)\.$') `
        -Message "Installer did not validate the signed package: $validation"
}

function Test-DeterministicPackage {
    param(
        [Parameter(Mandatory = $true)]
        [string]$ApplicationBinary
    )

    $binary = [System.IO.Path]::GetFullPath($ApplicationBinary)
    Assert-True -Condition ([System.IO.File]::Exists($binary)) `
        -Message "Package test binary does not exist: $binary"

    $temporaryBase = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath()).TrimEnd('\')
    $temporaryRoot = [System.IO.Path]::GetFullPath(
        (Join-Path $temporaryBase ("LeanRows-release-test-$PID-" + [guid]::NewGuid().ToString('N')))
    )
    Assert-True -Condition ($temporaryRoot.StartsWith(
            $temporaryBase + '\',
            [System.StringComparison]::OrdinalIgnoreCase)) `
        -Message 'Temporary package test directory escaped the system temporary directory.'

    [System.IO.Directory]::CreateDirectory($temporaryRoot) | Out-Null
    try {
        $version = & (Join-Path $PSScriptRoot 'Get-WorkspaceVersion.ps1')
        $firstDirectory = Join-Path $temporaryRoot 'first'
        $secondDirectory = Join-Path $temporaryRoot 'second'
        $first = & (Join-Path $PSScriptRoot 'Package-Windows.ps1') `
            -BinaryPath $binary -Version $version -OutputDirectory $firstDirectory
        $second = & (Join-Path $PSScriptRoot 'Package-Windows.ps1') `
            -BinaryPath $binary -Version $version -OutputDirectory $secondDirectory

        Assert-True -Condition ($first.Sha256 -eq $second.Sha256) `
            -Message 'Two packages from identical inputs produced different SHA-256 digests.'
        Test-ChecksumArtifact -Directory $firstDirectory
        Test-ChecksumArtifact -Directory $secondDirectory

        $extractDirectory = Join-Path $temporaryRoot 'extracted'
        [System.IO.Compression.ZipFile]::ExtractToDirectory($first.ZipPath, $extractDirectory)
        $packageRoot = @(Get-ChildItem -LiteralPath $extractDirectory -Directory)
        Assert-True -Condition ($packageRoot.Count -eq 1) `
            -Message 'Portable ZIP must contain one top-level directory.'

        $expectedNames = @(
            'install.ps1',
            'leanrows.exe',
            'LICENSE.txt',
            'manifest.json',
            'THIRD_PARTY_NOTICES.md',
            'uninstall.ps1',
            'UNSIGNED.txt'
        )
        $actualNames = @(
            Get-ChildItem -LiteralPath $packageRoot[0].FullName -File |
                Select-Object -ExpandProperty Name |
                Sort-Object
        )
        Assert-True -Condition (($actualNames -join ',') -eq (($expectedNames | Sort-Object) -join ',')) `
            -Message "Portable package contains an unexpected file set: $($actualNames -join ', ')"
        Assert-SameNotices -PackageRoot $packageRoot[0].FullName

        $manifest = Get-Content -LiteralPath (Join-Path $packageRoot[0].FullName 'manifest.json') `
            -Raw | ConvertFrom-Json
        Assert-True -Condition ([string]$manifest.signing_status -eq 'unsigned') `
            -Message 'Package manifest must disclose unsigned status.'
        # uninstall.ps1 refuses an installed manifest that names a file
        # outside its allow-list, so every file the package installs must be
        # on it.
        $uninstallText = [System.IO.File]::ReadAllText(
            (Join-Path $repositoryRoot 'installer/Uninstall-LeanRows.ps1'))
        $cleanupBlock = [regex]::Match(
            $uninstallText,
            '(?ms)\$allowedInstalledFiles\s*=\s*@\((?<body>.*?)\)')
        Assert-True -Condition $cleanupBlock.Success -Message 'Uninstaller file allow-list was not found.'
        $cleanupNames = @([regex]::Matches($cleanupBlock.Groups['body'].Value, "'(?<name>[^']+)'") |
                ForEach-Object { $_.Groups['name'].Value })
        $uncleaned = @($manifest.files | Where-Object { $_.install } |
                ForEach-Object { [string]$_.name } |
                Where-Object { $cleanupNames -notcontains $_ })
        Assert-True -Condition ($uncleaned.Count -eq 0) `
            -Message "The uninstaller's allow-list lacks installed files: $($uncleaned -join ', ')"
        $manifestExtensions = @($manifest.file_associations | Sort-Object)
        Assert-True -Condition (($manifestExtensions -join ',') -eq ($expectedExtensions -join ',')) `
            -Message 'Package manifest association set is not the approved set.'

        & (Join-Path $packageRoot[0].FullName 'install.ps1') -ValidateOnly | Out-Host

        Test-SignedPackageContract -ApplicationBinary $binary -TemporaryRoot $temporaryRoot
    }
    finally {
        $resolvedForCleanup = [System.IO.Path]::GetFullPath($temporaryRoot)
        if ($resolvedForCleanup.StartsWith(
                $temporaryBase + '\LeanRows-release-test-',
                [System.StringComparison]::OrdinalIgnoreCase) -and
            [System.IO.Directory]::Exists($resolvedForCleanup)) {
            Remove-Item -LiteralPath $resolvedForCleanup -Recurse -Force
        }
    }
}

if (-not [string]::IsNullOrWhiteSpace($ReleaseDirectory)) {
    # The release job checks the files it attaches; the contract checks
    # below run in windows.yml.
    Test-LinuxReleaseSet -Directory $ReleaseDirectory `
        -Version ([string](& (Join-Path $PSScriptRoot 'Get-WorkspaceVersion.ps1')))
    Write-Output 'LeanRows Linux release set passed.'
    return
}

Test-PowerShellParsing
Test-InstallerContract
Test-WindowsSourceContract
Test-WorkflowContract
Test-StorePackageContract
Test-LinuxReleaseSetCases
Test-LinuxReleaseDocsCases
Test-LinuxReleaseDocs -Root $repositoryRoot `
    -Version ([string](& (Join-Path $PSScriptRoot 'Get-WorkspaceVersion.ps1')))

if (-not [string]::IsNullOrWhiteSpace($BinaryPath)) {
    Test-WindowsBinaryMetadata -ApplicationBinary $BinaryPath
    Test-DeterministicPackage -ApplicationBinary $BinaryPath
}

if (-not [string]::IsNullOrWhiteSpace($ArtifactDirectory)) {
    Test-ChecksumArtifact -Directory $ArtifactDirectory -Signed:$Signed
}

Write-Output 'LeanRows release-engineering gates passed.'
