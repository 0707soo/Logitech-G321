# WDK 서명 드라이버 패키지 설치 및 검증

이 문서는 Windows 드라이버 키트(WDK)로 만든 G321 Control 패키지용입니다. Windows 버전에 맞는 구성 요소 드라이버와 확장 드라이버를 앱과 함께 설치합니다. 실제 설치에는 Microsoft 서명을 확인한 패키지가 필요합니다.

**직접 등록용 EXE와 함께 설치하지 마세요.** 휴대용 시험판에는 설치 프로그램과 오디오 효과(APO)가 없고, 서명 전 개발용 ZIP으로는 드라이버를 설치할 수 없습니다.

## 설치 대상

| Windows x64 클라이언트 | 빌드 | 구성 요소 클래스 | 패키지 안의 드라이버 폴더 |
| --- | --- | --- | --- |
| Windows 10 22H2 | 19045 | `SoftwareComponent` | `component`, `extension` |
| Windows 11 24H2·25H2 | 26100·26200 | `AudioProcessingObject` | `win11/component`, `win11/extension` |

표는 설치 프로그램이 구분하는 대상입니다. 실제 서명 패키지로 설치·재생·제거를 모두 검증한 목록은 아닙니다. Windows 11 26H2는 패키지 설계 당시 [Inf2Cat 공식 대상 목록](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/inf2cat)에서 x64 식별자를 확인하지 못해 제외했습니다. 표에 없는 빌드, Windows Server, ARM64, 32비트 PowerShell에서는 설치를 중단합니다.

G321 LIGHTSPEED USB 수신기는 한 대만 연결하세요. Windows 기본 USB Audio 드라이버는 유지하고 `046D:0B39`의 `MI_00` 헤드폰 출력에만 오디오 효과를 추가합니다. 나중에 같은 모델의 수신기를 연결하면 Windows가 같은 확장을 적용할 수 있습니다. Bluetooth 연결과 헤드셋 내부 EQ 설정은 지원하지 않습니다.

## 설치와 상태 확인

1. 서명된 ZIP의 출처와 체크섬을 확인하고 전체를 한 폴더에 푸세요. 실행 중인 G321 Control을 트레이에서도 종료하세요.
2. `Setup-G321.cmd`를 실행해 `1. 설치 전 확인`을 선택하세요. Windows 버전, 카탈로그 두 개의 서명 상태, G321 출력과 기존 Microsoft 효과를 확인합니다. 이 단계에서는 설치하지 않습니다.
3. 같은 파일을 다시 실행해 `2. 설치`를 선택하고 관리자 권한 요청을 승인하세요. 설치 프로그램이 해당 Windows 버전의 카탈로그에 INF와 DLL이 포함됐는지 확인합니다. 서명이 없거나 기존 효과 구성이 다르면 설치를 중단합니다. 실행 정책이나 Windows 보호 설정을 해제하지 마세요.
4. Windows가 다시 시작을 요청하면 작업을 저장하고 PC를 직접 다시 시작하세요. 같은 패키지에서 `2. 설치`를 다시 선택하면 설치를 이어갑니다. PC가 자동으로 재시작되지는 않습니다.
5. `Setup-G321.cmd`의 `3. 설치 상태 확인`에서 `PEQ=True`와 기존 Microsoft 효과 두 개를 확인하세요. 시작 메뉴에서 `G321 Control`을 일반 권한으로 열고 실제 재생음도 확인하세요. 등록만으로는 소리가 바뀌었다고 판단할 수 없습니다.

앱과 명령줄 도구는 `%ProgramFiles%\G321 Control\App`에 설치됩니다. 일반 사용자는 이 폴더의 파일을 수정할 수 없습니다. 개인 프리셋은 앱에서 저장하거나 `%LOCALAPPDATA%\G321 Control\preset`에 JSON 파일로 넣으세요. 설치하거나 제거해도 개인 설정은 유지됩니다.

메뉴 대신 x64 Windows PowerShell을 사용하려면 ZIP을 푼 폴더에서 아래 명령 중 필요한 것만 실행하세요. `Install`과 `Remove`에만 관리자 권한이 필요합니다.

```powershell
.\Setup-G321.ps1 -Action Plan | Format-List
.\Setup-G321.ps1 -Action Install
.\Setup-G321.ps1 -Action Status | Format-List
```

## 제거와 오류 해결

- **제거**: 앱을 종료하고 설치에 사용한 `Setup-G321.cmd`에서 `4. 제거`를 선택하세요. 관리자 PowerShell에서는 `.\Setup-G321.ps1 -Action Remove`를 실행하세요. 수신기가 없어도 제거할 수 있습니다. 다시 시작하라는 안내가 나오면 PC를 다시 시작한 뒤 같은 제거 작업을 반복하세요.
- **다른 버전으로 변경**: 기존 패키지로 먼저 제거한 뒤 새 버전을 설치하세요. Windows 10과 11 사이에서 운영체제를 바꾸기 전에도 먼저 제거하세요. 다른 버전의 앱이나 드라이버를 자동으로 덮어쓰거나 다른 Windows 버전용 드라이버를 임의로 제거하지 않습니다.
- **설치 실패**: 이번에 추가한 드라이버만 확장 드라이버부터 제거합니다. 확장 드라이버를 제거하지 못하면 구성 요소 드라이버는 남겨 둡니다. 복구도 실패하면 최초 오류, 복구 오류와 `%windir%\inf\setupapi.dev.log`를 함께 확인하세요.
- **제거 후 확인**: 수신기를 다시 연결하고 `PEQ=False`인지 확인하세요. Microsoft 효과, 채널 수와 샘플레이트도 설치 전과 비교하세요. 개인 설정과 백업은 유지됩니다.

### 설치 전 백업 확인

설치 프로그램은 재생 장치의 레지스트리와 권한을 `%ProgramFiles%\G321 Control\Backups`에 백업합니다. 두 번 내보낸 결과와 대상 장치 ID가 일치해야 설치를 진행합니다.

`manifest.json`과 `endpoint.reg`는 비교용입니다. **레지스트리 파일 전체를 병합하지 마세요.** 나중에 변경한 설정을 덮어쓰면서 새로 등록한 값은 남길 수 있습니다.

백업을 시험하려면 본인의 백업 폴더를 일반 사용자 권한으로 읽을 수 있는 위치에 복사하세요. 패키지 폴더에서 관리자 권한 없이 다음 명령을 실행하세요.

```powershell
.\Test-G321Recovery.ps1 -Backup 'C:\검사용 백업 폴더'
```

현재 사용자의 임시 레지스트리 키에만 값을 기록한 뒤 다시 내보내 원본과 비교합니다. 실제 재생 장치에 복원하지 않습니다.

## 개발자용 빌드와 서명

### Windows 10과 11의 차이

- [Microsoft APO 배포 지침](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/deploying-audio-processing-objects)에 따라 Windows 10과 11에서 구성 요소 클래스를 구분합니다. Hardware Dev Center의 배포 레이블에도 OS 상한과 하한을 지정하고 실제 검증 대상만 선택하세요.
- 두 패키지는 같은 장치와 확장으로 업데이트할 수 있도록 USB 하드웨어 ID, 자식 구성 요소 ID, [ExtensionId](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/using-an-extension-inf-file)를 유지합니다. INF와 CAT 파일 이름은 구분합니다. Windows 10의 전역 COM 등록(`HKCR`)을 Windows 11의 장치별 등록(`HKR\Classes`)으로 옮길 때는 [새 CLSID](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/implementing-audio-processing-objects)가 필요합니다.
- Windows 10의 CLSID는 `{D22C0B6A-CBAA-4E95-AB97-1132A464B491}`, Windows 11의 CLSID는 `{397317F1-6AF3-4D20-86E7-D52903C60B1A}`입니다. 출력 설정의 속성 키는 두 환경 모두 `{D22C0B6A-CBAA-4E95-AB97-1132A464B491},3`입니다.
- 두 확장은 `GLOBAL` 오디오 인터페이스의 헤드폰 노드에 엔드포인트 효과(EFX)를 등록합니다. Microsoft의 기존 효과(SFX·MFX)와 제어판은 유지합니다. 효과 구성, 속성값 또는 형식이 예상과 다르면 설치하지 않습니다. 특히 Windows 11의 실제 장치 구성은 별도 검증이 필요합니다.

### 빌드와 서명 전 검사

신뢰할 수 있는 소스의 저장소 루트에서 실행하세요. 예시 경로는 설치한 WDK와 SDK의 실제 도구 위치로 바꾸세요.

```powershell
.\tools\Build-G321Package.ps1 -InfVerif 'C:\WDK\InfVerif.exe' -Inf2Cat 'C:\WDK\Inf2Cat.exe'
.\tools\Test-G321Package.ps1 -MockOnly
.\tools\Test-G321Recovery.ps1 -SelfTest
```

빌드 스크립트는 `x86_64-pc-windows-msvc`용 앱과 DLL을 만듭니다. INF 네 개를 `InfVerif /u`로 검사한 뒤 `Inf2Cat`으로 Windows 10용 `10_VB_X64`, Windows 11용 `10_GE_X64,10_25H2_X64` 카탈로그를 만듭니다. `-MockOnly`와 `-SelfTest`는 장치나 레지스트리를 변경하지 않습니다.

### 서명과 배포 파일 검증

1. `target/packages`의 `G321-Control-Windows-x64-unsigned.zip`을 보관하고 복사본을 별도 폴더에 푸세요. 제출하기 전에 `DriverVer`와 장치 ID 사용 권한을 확인하세요.
2. [Microsoft 서명 요건](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/code-signing-reqs)에 따라 각 드라이버 패키지를 Partner Center에 제출하세요. 보호된 오디오 엔진에서 실행하려면 [PETrust](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/inf-signatureattributes-section) 요건과 HLK 시험 결과를 별도로 확인하세요. `PETrust=true`를 INF에 기재하거나 카탈로그 서명을 확인하는 것만으로는 보호된 환경에서의 실행을 보장하지 않습니다.
3. 운영체제별 폴더에서 Microsoft가 반환한 INF·CAT·DLL만 교체하세요. 원본 `SHA256SUMS.txt`는 유지하고 반환된 CAT을 다시 만들지 마세요.
4. 같은 소스에서 아래 첫 번째 명령으로 카탈로그 네 개와 각 파일의 포함 여부를 검증하고 `G321-Control-Windows-x64-signed.zip`을 만드세요. 새 ZIP을 푼 뒤 두 번째 명령으로 파일 목록과 새 체크섬을 확인하세요.

```powershell
.\tools\Build-G321Package.ps1 -SignedPackage 'C:\빌드\서명본' -SignTool 'C:\SDK\signtool.exe'
.\tools\Test-G321Package.ps1 -Package 'C:\빌드\새 ZIP을 푼 폴더' -ManifestOnly
```

`-ManifestOnly`는 배포자 신원이나 PETrust를 확인하지 않습니다. 별도 검사 옵션 없이 패키지를 시험할 때는 G321을 연결한 시험 PC에서 일반 사용자 권한으로 서명 전 빌드만 사용하세요. 소스와 패키지의 INF를 비교하고 소스의 확장 INF를 이용해 임시 사용자 레지스트리 키에 값이 올바르게 기록되는지 확인합니다. 실제 설치는 하지 않습니다.

## 실제 출력 검증

1. 낮은 음량으로 시작하세요. 설치 전후 같은 조건(공유 모드, 48 kHz 스테레오, 같은 Microsoft 효과 설정)에서 250 Hz와 4 kHz 신호의 실효값(RMS)을 비교하세요. 다른 출력 장치와 G321 마이크도 확인하세요.
2. 새 재생 스트림과 Windows 오디오 추적으로 보호된 오디오 엔진에서 APO가 로드되는지 확인하세요. 루프백이 EFX 앞의 신호를 캡처한다면 독립 입력과 헤드폰 측정 장비를 사용하세요.
3. 재생을 유지한 채 `실시간 적용 시작`을 누르고 두 프리셋을 번갈아 선택하세요. 소리가 끊기거나 튀지 않는지, `원음 (EQ 끔)`을 선택하면 원래 출력으로 돌아오는지 확인하세요. Windows의 오디오 향상 기능 전체를 끄면 Microsoft 효과까지 꺼져 G321 EQ만 비교할 수 없습니다.
4. G HUB 실행, 다른 출력으로 전환, 수신기 재연결, PC 재시작, 패키지 제거 후에도 각각 다시 확인하세요. 독립 시험 프로그램의 측정 결과와 실제 재생 결과를 구분해 기록하세요.
