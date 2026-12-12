# G321 Control 설치 패키지

이 문서는 Windows 오디오 효과(APO)와 앱을 함께 설치하는 패키지용이다. **휴대용 시험판에는 설치 프로그램과 APO가 없다.** 서명되지 않은 개발용 ZIP으로는 드라이버를 설치할 수 없다.

## 설치 대상

| x64 클라이언트 | 빌드 | 설치할 구성 요소 | 패키지 안의 드라이버 폴더 |
| --- | --- | --- | --- |
| Windows 10 22H2 | 19045 | `SoftwareComponent` | `component`, `extension` |
| Windows 11 24H2 · 25H2 | 26100 · 26200 | `AudioProcessingObject` | `win11/component`, `win11/extension` |

표는 설치 프로그램이 선택할 수 있는 대상이다. 실제 서명 패키지와 G321으로 설치·재생·제거를 확인한 목록은 아니다. Windows 11 26H2(26300)는 [Inf2Cat의 공식 대상 목록](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/inf2cat)에서 해당 x64 식별자를 확인하지 못해 제외했다. 그 밖의 빌드, Windows Server, ARM64 및 32비트 PowerShell에서도 설치를 중단한다.

G321 LIGHTSPEED USB 수신기를 한 대만 연결한다. Windows 기본 USB Audio 드라이버를 유지하고 `046D:0B39`의 `MI_00` 헤드폰 출력에 오디오 효과를 추가한다. Bluetooth 연결과 헤드셋 내부의 EQ 설정은 지원하지 않는다. 설치 시점에 수신기가 한 대여도 같은 모델을 나중에 연결하면 Windows가 같은 확장을 적용할 수 있다.

## 설치와 상태 확인

1. 배포처와 ZIP의 체크섬을 확인하고, 서명된 설치용 ZIP 전체를 한 폴더에 푼다. 기존 G321 Control 창과 트레이 앱도 종료한다.
2. `Setup-G321.cmd`를 더블클릭한다. `1. 설치 전 확인`에서 Windows 버전, 두 카탈로그의 서명 상태, G321 출력과 기존 Microsoft 효과를 확인한다. 이 단계는 설치하지 않는다.
3. 다시 실행해 `2. 설치`를 선택한다. 이때 Windows가 요청하는 관리자 권한을 승인한다. 설치 프로그램은 해당 OS의 두 카탈로그와 INF·DLL의 소속을 확인한다. 서명이 없거나 기존 효과 구성이 다르면 중단한다. 실행 정책이나 Windows 보호 설정을 해제하지 않는다.
4. Windows가 재시작을 요구하면 작업을 저장하고 직접 재시작한 뒤 같은 패키지에서 다시 `2. 설치`를 선택한다. 설치 프로그램이 PC를 자동으로 재시작하지는 않는다.
5. 시작 메뉴의 `G321 Control`을 일반 사용자로 실행한다. `3. 설치 상태 확인`에서 `PEQ=True`와 기존 Microsoft 효과 두 개를 확인한다. 등록 여부는 실제 재생되는 소리에 EQ가 적용됐다는 증거가 아니다.

앱과 CLI는 `%ProgramFiles%\G321 Control\App`에 설치한다. 이 폴더의 파일은 일반 사용자가 수정할 수 없다. 추가 프리셋은 앱에서 저장하거나 `%LOCALAPPDATA%\G321 Control\preset`에 넣는다. 개인 설정은 설치·제거할 때 지우지 않는다.

같은 작업을 패키지 루트의 x64 Windows PowerShell에서 실행할 수도 있다. 필요한 명령 하나만 선택한다. `Install`과 `Remove`에만 관리자 권한이 필요하다.

```powershell
.\Setup-G321.ps1 -Action Plan | Format-List
.\Setup-G321.ps1 -Action Install
.\Setup-G321.ps1 -Action Status | Format-List
```

## 제거와 실패 시 조치

- **제거**: 프로그램을 종료하고 설치에 사용한 패키지의 `Setup-G321.cmd`에서 `4. 제거`를 선택한다. 관리자 PowerShell에서는 `.\Setup-G321.ps1 -Action Remove`를 사용한다. 수신기를 분리해도 제거할 수 있다. 재시작이 필요한 경우 재시작 후 같은 제거 작업을 다시 실행한다.
- **다른 버전 설치**: 설치 파일이나 사용자 추가 파일이 섞였다면 먼저 확인한다. 다른 버전의 앱이나 드라이버를 자동으로 덮어쓰지 않는다. 기존 패키지로 제거한 다음 새 버전을 설치한다. Windows 버전 계열을 바꾸기 전에도 먼저 제거한다. 다른 계열의 드라이버가 남아 있으면 자동으로 제거하지 않는다.
- **설치 실패**: 설치 프로그램은 이번에 추가한 드라이버만 확장, 구성 요소 순서로 제거한다. 확장 제거가 끝나지 않으면 구성 요소를 남겨 둔다. 복구에도 실패했다면 처음 오류와 복구 오류, `%windir%\inf\setupapi.dev.log`를 함께 확인한다.
- **제거 후 확인**: 수신기를 다시 연결하고 `PEQ=False`, Microsoft 효과, 채널 수와 샘플레이트가 복구됐는지 확인한다. 별도 설정 파일과 백업은 남아 있다.

설치 전 재생 장치의 레지스트리와 권한을 `%ProgramFiles%\G321 Control\Backups`에 백업한다. 두 번 내보낸 결과와 대상 ID가 일치해야 설치가 진행된다. `manifest.json`과 `endpoint.reg`는 비교용이다. 레지스트리 파일 전체를 병합하면 사용자가 나중에 바꾼 설정을 덮어쓰면서 새 등록값은 남길 수 있다.

복원 가능성을 점검하려면 본인의 백업을 읽을 수 있는 개인 폴더로 복사하고, 관리자 권한이 없는 PowerShell에서 `.\Test-G321Recovery.ps1 -Backup 'C:\검사용 백업 폴더'`를 실행한다. 이 시험은 현재 사용자의 임시 레지스트리 키로만 데이터를 옮기고 다시 내보내 비교한다. 실제 출력 장치에 복원하지는 않는다.

## 개발자용: 두 Windows 버전을 하나로 묶기

- [Microsoft의 APO 배포 지침](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/deploying-audio-processing-objects)에 따라 Windows 10과 11의 구성 요소 클래스를 분리한다. Hardware Dev Center의 배포 레이블에도 OS 상한과 하한을 지정하고 실제 검증 대상만 선택한다.
- USB 하드웨어 ID, 자식 구성 요소 ID, [ExtensionId](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/using-an-extension-inf-file)는 동일한 장치와 확장의 업데이트 관계를 유지한다. 두 패키지의 INF와 CAT 이름은 구분한다. Windows 10의 전역 COM 등록(`HKCR`)을 Windows 11의 장치별 등록(`HKR\Classes`)으로 옮길 때는 [새 CLSID가 필요하다](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/implementing-audio-processing-objects).
- Windows 10은 `{D22C0B6A-CBAA-4E95-AB97-1132A464B491}`, Windows 11은 `{397317F1-6AF3-4D20-86E7-D52903C60B1A}`를 사용한다. 출력 설정의 속성 키는 두 환경 모두 `{D22C0B6A-CBAA-4E95-AB97-1132A464B491},3`이다.
- 두 확장은 `GLOBAL` 오디오 인터페이스의 헤드폰 노드에 EFX를 등록한다. Microsoft SFX·MFX와 제어판은 유지한다. 기존에 확인한 Microsoft 효과 체인과 속성값·형식이 일치하지 않으면 설치하지 않는다. 특히 Windows 11의 실제 장치 구성은 별도 검증이 필요하다.

신뢰하는 소스 체크아웃에서 아래 명령을 실행한다. 예시 경로는 설치된 WDK와 SDK의 실제 도구 위치로 변경한다.

```powershell
.\tools\Build-G321Package.ps1 -InfVerif 'C:\WDK\InfVerif.exe' -Inf2Cat 'C:\WDK\Inf2Cat.exe'
.\tools\Test-G321Package.ps1 -MockOnly
.\tools\Test-G321Recovery.ps1 -SelfTest
```

빌더는 `x86_64-pc-windows-msvc` 대상으로 앱과 DLL을 빌드한다. INF 네 개를 `InfVerif /u`로 검사하고 `Inf2Cat`으로 Windows 10용 `10_VB_X64`, Windows 11용 `10_GE_X64,10_25H2_X64` 카탈로그를 만든다. `-MockOnly`와 `-SelfTest`는 장치나 레지스트리를 변경하지 않는다.

1. `target/packages` 아래의 `G321-Control-Windows-x64-unsigned.zip`을 보관하고 별도 폴더에 푼다. 제출 전 DriverVer와 장치 ID 사용 권한을 확인한다.
2. [Microsoft 서명 요건](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/code-signing-reqs)에 따라 Partner Center에 각 드라이버 패키지를 제출한다. 보호된 오디오 엔진에서 실행하려면 [PETrust](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/inf-signatureattributes-section)에 필요한 기능과 HLK 시험 결과를 별도로 확인한다. INF에 `PETrust=true`를 적거나 카탈로그 서명이 유효하다는 사실만으로 보호된 환경에서 로드할 수 있다고 판단하지 않는다.
3. Microsoft가 반환한 INF·CAT·DLL만 해당 OS 폴더에 교체한다. 원본 `SHA256SUMS.txt`를 유지한다. 반환된 CAT을 다시 생성하지 않는다.
4. 같은 소스 체크아웃에서 다음 명령으로 네 카탈로그와 각 파일의 소속을 검증하고 `G321-Control-Windows-x64-signed.zip`을 만든다. 새 ZIP을 풀고 파일 목록과 새 체크섬을 확인한다.

```powershell
.\tools\Build-G321Package.ps1 -SignedPackage 'C:\빌드\서명본' -SignTool 'C:\SDK\signtool.exe'
.\tools\Test-G321Package.ps1 -Package 'C:\빌드\새 ZIP을 푼 폴더' -ManifestOnly
```

`-ManifestOnly`는 배포자 신원이나 PETrust를 확인하지 않는다. 옵션 없는 패키지 시험은 G321을 연결한 별도 시험 PC에서 미서명 빌드와 일반 사용자 권한으로만 실행한다. 소스와 패키지의 INF를 비교하고 소스의 확장 INF로 임시 사용자 레지스트리 키에 기록할 형식을 시험한다. 실제 설치는 하지 않는다.

## 실제 출력 검증

1. 낮은 음량에서 시작한다. 설치 전후 같은 조건(공유 모드, 48 kHz 스테레오, 같은 Microsoft 효과 설정)으로 250 Hz와 4 kHz 신호의 RMS를 비교한다. 다른 출력과 G321 마이크도 함께 확인한다.
2. 새 재생 스트림과 Windows 오디오 추적으로 보호된 오디오 엔진에서 APO가 로드되는지 확인한다. 루프백이 EFX 앞의 신호를 캡처한다면 독립 입력과 헤드폰 측정 장비를 사용한다.
3. 출력 창에서 신호를 계속 재생한 채 두 프리셋을 번갈아 선택한다. 재생 중 설정이 바뀌는지, 끊김이나 튀는 소리가 없는지, EQ를 끄면 원래 출력으로 돌아오는지 확인한다. Windows 전체 오디오 향상 기능을 끄면 Microsoft 효과까지 꺼지므로 G321 EQ만 비교할 수 없다.
4. G HUB 실행, 다른 출력 전환, 수신기 재연결, 재부팅과 제거 후에도 다시 확인한다. 독립 호스트에서 측정한 결과와 실제 출력을 구분해 기록한다.
