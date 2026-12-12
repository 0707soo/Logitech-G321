# G321용 Windows APO 패키지

이 문서는 별도로 빌드하고 서명하는 APO 개발 패키지에만 해당한다. GitHub Releases의 휴대용 시험판에는 APO와 설치 스크립트가 없다. 대상은 Windows 10 22H2 x64(빌드 19045)의 G321 USB 헤드폰 출력이다. ZIP 안의 component는 SoftwareComponent INF·CAT·DLL, extension은 Extension INF·CAT이다. Windows가 기본 USB Audio 드라이버를 계속 사용한다. G321 하드웨어 EQ는 미확인이다.

## 설치 전 확인

APO 패키지의 압축을 풀고, 그 폴더에서 x64 Windows PowerShell로 아래 명령을 실행한다. 이 명령은 설치하지 않는다.

```powershell
.\Manage-G321.ps1 -Action Plan | Format-List
```

`Plan`은 G321 재생 장치 ID, 기존 Microsoft 오디오 효과, 카탈로그 두 개의 서명 상태를 표시한다. 실측한 기본 효과 체인과 값·형식이 다르거나 기존 사용자 FX 그룹이 있으면 설치를 중단한다. 이 버전은 등록값이 일치하는 Windows 10 시스템을 대상으로 한다. 여러 G321 수신기가 연결되어 있으면 하나만 연결한 상태에서 진행한다. PnP의 등록 단위는 USB 모델과 인터페이스이므로 이후 동일 모델을 연결하면 같은 확장이 매칭될 수 있다.

기존 MSFX 설정은 그대로 두고 G321 오디오 인터페이스 GLOBAL의 FX 그룹에서 헤드폰 노드에만 연결한다. Microsoft 표시 이름, 효과 제어판, SFX·MFX CLSID와 각각의 기본 모드는 원래 값을 사용한다. 별도 EFX 슬롯과 스트리밍 모드에 G321 PEQ를 넣는다. 장치별 음량, 기본 출력, 마이크, 향상 기능 사용 여부는 설치 관리자가 조절하지 않는다. Windows의 오디오 향상 기능이 꺼져 있으면 이를 결과 기록에 포함한다.

## 서명 준비

1. 배포 리비전과 DriverVer를 확정하고, Windows 10 x64용 Release DLL을 빌드한다. 빌더는 x86_64-pc-windows-msvc 대상과 프로젝트의 target 폴더를 명시한다. 두 INF에 지정한 CLSID·USB ID·ExtensionId를 검토한다. PowerShell 빌더는 각 INF에 InfVerif /u를 실행하고 Inf2Cat /os:10_VB_X64로 카탈로그를 만든다. 두 CAT은 이 시점에 미서명이다. 바이너리나 INF를 수정하면 카탈로그를 다시 만들어야 한다.
2. Microsoft Hardware Developer Program에 등록하고 Partner Center 조직에 유효한 인증서를 연결한다. 제출물 서명에는 계정·제출 유형이 허용하는 인증서와 SHA-256을 사용한다. 제출 인증서, PnP 카탈로그 신뢰, 보호된 오디오 프로세스에서 허용되는 서명 속성은 별개다. [인증서 요구사항](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/code-signing-reqs)
3. 보호된 audiodg를 대상으로 하는 component INF는 DLL에 SignatureAttributes.PETrust를 요청한다. 해당 Windows 10 대상의 HLK 오디오·SysFX·장치 설치/제거 및 보호 미디어 관련 기능·시험 요구사항을 Partner Center에서 확인하고 지정된 테스트 환경에서 수행한다. 필요한 경우 Microsoft가 승인한 사전 프로덕션 서명을 사용해 시험한 뒤 HLK 결과와 두 연계 패키지를 제출한다. 일반 Authenticode 서명이나 단순 attestation 결과만으로 PETrust가 부여된다고 판단할 수 없다. 보호 기능 변경이나 테스트 서명 모드를 사용하는 단계는 이 배포 경로에 없다. [서명 방식](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/driver-signing-offerings) · [SignatureAttributes](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/inf-signatureattributes-section)
4. Microsoft가 반환한 최종 INF·CAT·DLL을 각각 원래의 component/extension 폴더에 배치한다. 반환 후 CAT을 재생성하거나 파일을 수정하면 다시 검증해야 한다. Windows 10용 APO의 클래스는 SoftwareComponent이며 배포 레이블에는 Windows 10 상한을 지정한다. 타사 USB ID가 들어간 공개 배포에는 해당 HWID의 제출·배포 권한도 확인한다. 이 작업에서 계정 등록, 제출, 외부 공개는 수행하지 않았다. [Windows 10 배포](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/deploying-audio-processing-objects)

서명 도구가 있는 빌드 PC에서 두 카탈로그와 각 파일의 소속을 확인하고 Partner Center의 서명 결과에서 보호 환경 속성도 확인한다. 다음 명령은 패키지 루트 기준이다.

```powershell
signtool verify /v /kp /c component\g321peq.cat component\g321peq.inf
signtool verify /v /kp /c component\g321peq.cat component\g321_apo.dll
signtool verify /v /kp /c extension\g321extension.cat extension\g321extension.inf
```

### 서명본 다시 묶기

신뢰할 수 있는 소스 체크아웃에서 아래 명령을 실행한다. 원본 미서명 ZIP은 보관하고, 별도 폴더에 압축을 풀어 4단계의 파일만 교체한다. 기존 SHA256SUMS.txt를 남겨 두어야 바뀌지 않아야 할 파일을 대조할 수 있다.

```powershell
.\tools\Build-G321Package.ps1 -SignedPackage <서명본 폴더> -SignTool <signtool.exe 경로>
.\tools\Test-G321Package.ps1 -Package <새 ZIP을 푼 폴더> -ManifestOnly
```

빌더는 서명된 두 CAT과 소속 파일을 확인하고 새 체크섬과 ZIP을 만든다. `-ManifestOnly`는 파일 목록과 해시만 검사하며 배포자 신원이나 PETrust를 증명하지 않는다. 파일 검증에는 소스 저장소의 검사 스크립트를 사용한다. ZIP 안의 스크립트를 실행하지 않는다.

`Test-G321Package.ps1 -MockOnly`와 `Test-G321Recovery.ps1 -SelfTest`는 장치와 레지스트리를 건드리지 않는다. 옵션을 생략한 패키지 시험은 서명 전 빌드 전용이며, G321을 연결한 일반 사용자 PowerShell에서만 실행한다. 원본과 같은 INF인지 확인하고 소스 체크아웃의 확장 INF로 임시 HKCU 키를 시험한다. 실제 설치는 호출하지 않는다.

## 서명 후 설치와 복구

관리자 x64 PowerShell에서 서명된 패키지 폴더로 이동한다.

```powershell
.\Manage-G321.ps1 -Action Install
.\Manage-G321.ps1 -Action Status | Format-List
```

관리자는 설치 전에 현재 Render 키와 권한을 %ProgramFiles%\G321 Control\Backups에 저장하고 두 번 내보낸 결과가 같은지 확인한다. 별도의 복원 리허설은 일반 사용자 PowerShell에서 Test-G321Recovery.ps1 -Backup <백업 폴더>로 수행한다. 복원 리허설은 백업 원본을 읽기만 하며, 모든 키 경로를 임시 HKCU 경로로 다시 만든다. 관리자 권한으로는 실행할 수 없다.

PnPUtil은 구성 요소를 먼저 스테이징한 뒤 확장을 적용한다. 설치 중 실패하면 이번 호출에서 새로 스테이징한 패키지만 역순으로 제거한다. 확장 제거에 실패하거나 재시작이 필요하면 구성 요소를 남겨 둔다. 롤백이 끝나지 않았다면 표시된 두 오류와 남은 패키지를 확인한 뒤 다시 시도한다.

Windows가 재시작을 요구하면 작업을 저장한 뒤 재시작하고 Status에서 PEQ=True와 원래 Microsoft CLSID 둘을 확인한다. 구성 요소 설치 뒤 재시작하라는 안내가 나오면 PC를 재시작한다. 그 뒤 `Status`에서 `PEQ=False`라면 같은 버전으로 `Install`을 다시 실행한다. 스테이징만으로는 로드나 음질 개선을 확정할 수 없다.

제거 시 같은 리비전의 패키지를 사용한다. 두 패키지의 드라이버 저장소 원본 INF 이름·공급자·파일 해시를 모두 확인한 뒤 해당 oem 번호만 사용한다. 장치 분리 중에도 제거를 요청할 수 있다. 확장 제거에 재시작이 필요하면 재시작 후 같은 버전으로 Remove를 다시 실행한다.

```powershell
.\Manage-G321.ps1 -Action Remove
.\Manage-G321.ps1 -Action Status | Format-List
```

제거 후 G321을 재연결하고 PEQ=False, 원래 MSFX 값과 채널·샘플레이트를 확인한다. 불일치하면 백업 manifest의 endpoint ID와 SHA-256을 확인하고 현재 FxProperties와 endpoint.reg를 대조한다. 백업의 권한과 값은 복구 기준이다. 전체 레지스트리 병합은 나중에 바뀐 사용자 설정까지 덮어쓰며 새 등록값을 제거할 수 없으므로 사용하지 않는다. 드라이버가 재구성되지 않으면 Windows의 장치 설치 로그 %windir%\inf\setupapi.dev.log에서 두 INF의 적용·제거 결과를 확인하고 동일 서명 패키지로 제거를 재시도한다.

## 실제 출력 인수 시험

1. 같은 음량·공유 모드·48 kHz 스테레오·Microsoft 효과 설정으로 설치 전 250 Hz와 4 kHz 신호의 RMS를 기록한다. 다른 출력 1개 이상과 G321 마이크의 효과 체인·동작도 기록한다. 청력 보호를 위해 낮은 레벨에서 시작한다.
2. 설치 후 새 스트림을 열고 Status 및 Windows 오디오 추적으로 G321 그래프의 APO 로드를 확인한다. 설치 전과 같은 신호를 같은 조건에서 측정해 g321-peq 합산 응답과 비교한다. WASAPI 루프백의 캡처 지점이 EFX 앞이면 EFX를 측정할 수 없으므로 헤드폰 커플러 및 독립 입력을 사용한다. 다른 출력과 마이크의 결과도 전후 비교한다.
3. 설치한 APO 패키지와 같은 배포본의 GUI를 사용한다. GUI에서 **원음 (EQ 끔)**을 선택한 뒤 **G321 출력에 설정 저장**을 누르면 활성 G321 재생 엔드포인트의 전용 속성 {D22C0B6A-CBAA-4E95-AB97-1132A464B491},3에 PEQ·Bypass 설정을 기록한다. 저장 여부를 다시 읽어 확인하고 그래프가 재초기화된 뒤 같은 신호를 측정한다. 기존 인스턴스는 초기화 당시 설정을 유지한다. 접근 거부 시 GUI는 저장 실패를 표시한다. 장치 등록 상태 표시는 오디오 엔진 로드의 증거로 사용할 수 없다. Windows 전체 향상 기능을 끄면 Microsoft 효과도 함께 꺼져 PEQ 단독 Bypass 비교에 사용할 수 없다.
4. G HUB 실행, 다른 출력 전환, G321 재연결, 재부팅 후 재측정한다. 제거 후 원래 효과 체인과 출력 레벨이 복구되었는지 기록한다. 서명 전 독립 호스트 결과와 실제 audiodg·음향 측정 결과는 구분한다.
