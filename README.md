# G321 Control

Logitech G321 LIGHTSPEED의 배터리를 확인하고 EQ를 조절하는 Windows 프로그램입니다. Logitech 공식 프로그램은 아닙니다.

## 설치하기
새 EXE 설치 시험판은 PowerShell 없이 실행됩니다. G321 LIGHTSPEED 수신기를 연결한 Windows PC에서 실제 EQ를 확인하려면 [EXE 설치 시험판 안내](package/NATIVE-SETUP.md)를 참고하세요. 이전 스크립트형 시험판은 PowerShell 실행 정책에 따라 시작이 차단될 수 있습니다.

[GitHub Releases](https://github.com/0707soo/Logitech-G321/releases)의 `v0.1.0-preview.2`는 EQ를 편집하고 미리 보는 시험판입니다. 공개 ZIP을 모두 받아도 실제 재생음의 EQ는 바뀌지 않습니다.

이전 **스크립트형 직접 등록 시험판**도 별도 가상 오디오 장치나 외부 드라이버 대신 G321 LIGHTSPEED의 Windows 재생 장치에 G321 Control의 오디오 효과(APO)를 등록합니다. Windows 10 22H2와 Windows 11 24H2·25H2 x64를 대상으로 하지만, 헤드셋을 연결한 실제 재생 시험은 남아 있습니다. [직접 등록과 시험 방법](package/DIRECT-DEPLOYMENT.md)

기존 Microsoft 서명 드라이버 경로는 [WDK 패키지 안내](package/DEPLOYMENT.md)에 따로 설명합니다. 두 설치 방식을 같은 G321 출력에 함께 사용하지 마세요.

## 배터리 확인

창 위쪽과 작업 표시줄 알림 영역(트레이)에 배터리 잔량이 표시됩니다. `×`는 수신기 미연결, `?`는 잔량을 확인할 수 없는 상태입니다. 창을 최소화해도 프로그램은 계속 실행되며, 트레이 아이콘을 누르면 창이 다시 열립니다.

배터리만 한 번 보려면 PowerShell에서 `.\g321-control.exe battery`를 실행합니다.

## EQ 조절하기

- 기본 화면에서는 **60 Hz부터 15 kHz까지** 주파수별 슬라이더로 저음·중음·고음의 크기를 조절합니다. **고급 설정**에서는 주파수와 필터의 세부 값을 직접 바꿀 수 있습니다. 가져온 프리셋은 원래 주파수와 필터를 유지합니다.
- 프리셋 목록에서 항목을 선택하거나 **JSON 가져오기**로 파일을 열면 편집값이 바뀝니다. 실제 출력에 쓰려면 설치한 프로그램에서 **출력 적용 활성화**를 누르고 Windows 권한 요청을 확인하세요. 별도로 열리는 출력 창에서 프리셋을 선택하거나 가져오면 설정이 바로 G321으로 전달됩니다. 개인 프리셋은 일반 창에서 불러온 뒤 출력 창을 열고 `G321 출력에 적용`을 누르거나, 출력 창에서 내보낸 JSON을 가져오세요. APO는 재생을 멈추지 않고 새 설정을 읽도록 구현했습니다.
- 권한이 없거나 수신기가 연결되어 있지 않으면 편집값만 바뀝니다. 실행하거나 수신기를 다시 연결하는 것만으로는 설정을 보내지 않습니다. 출력 설정을 보냈다는 표시가 실제 음향 검증을 뜻하지는 않습니다.
- `Default`는 모든 조절값이 0 dB인 프리셋입니다. `원음 (EQ 끔)`은 EQ 처리를 건너뜁니다.

### 저장과 파일 이동

**이 PC에 편집값 저장**은 다음 실행에 쓸 설정만 저장합니다. 별도로 보관하려면 **내 프리셋 이름**을 입력하고 **저장**을 누르세요. 이름이 같으면 덮어쓰기를 확인합니다.

다른 PC로 옮길 때는 **JSON 내보내기**로 저장하고, 다른 PC에서 **JSON 가져오기**로 엽니다. 여러 JSON을 추가하려면 `%LOCALAPPDATA%\G321 Control\preset`에 넣고 **다시 검색**을 누르세요. AutoEQ ParametricEQ 파일도 가져올 수 있습니다(64 KiB, 필터 10개 이내).

내부 저장 파일에 문제가 생기면 프로그램이 **이 PC: 읽기 전용**으로 표시합니다. 읽을 수 있는 프리셋을 내보낸 뒤 프로그램을 닫고 `%LOCALAPPDATA%\G321 Control\presets.json` 이름을 바꿔 보관하세요. 프로그램을 다시 열어 JSON을 가져오고 이름을 지정해 저장하면 됩니다.

## 개발과 검증

- [배터리 조회 방식과 장치 식별](DEVICE_PROTOCOL.md)
- [개발 기록과 검증 범위](MILESTONES.md)
- [APO 빌드·서명·설치·제거 안내](package/DEPLOYMENT.md)

소스 빌드에는 Rust MSVC 도구 체인, Visual C++ Build Tools와 Windows SDK가 필요합니다. Microsoft 서명 드라이버 패키지를 따로 만들 때는 Windows WDK도 필요합니다. 직접 등록 시험판의 조립에는 WDK가 필요하지 않습니다.

```powershell
cargo fetch --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo build --workspace --release --locked --offline --target x86_64-pc-windows-msvc --target-dir target
cargo test --workspace --release --locked --offline
.\tools\Test-Gui.ps1 -DeviceState Disconnected -Executable .\target\x86_64-pc-windows-msvc\release\g321-control-gui.exe
.\tools\Test-G321Package.ps1 -MockOnly
.\tools\Test-G321Recovery.ps1 -SelfTest
```

GUI 시험은 별도 설정 폴더를 사용합니다. 모의 설치·복구 시험은 시스템 드라이버와 레지스트리를 변경하지 않습니다.

직접 등록 시험판은 일반 빌드와 다른 출력 폴더에 만듭니다. `$notices`에는 해당 빌드에 사용한 라이브러리의 라이선스와 고지문 파일 경로를 지정하세요.

```powershell
cargo build --workspace --release --locked --target x86_64-pc-windows-msvc --target-dir target/direct --features g321-apo/direct-registration
$source = git rev-parse HEAD
$payload = "target/G321-Control-native-payload-x64.zip"
python tools/Build-G321Direct.py --binaries target/direct/x86_64-pc-windows-msvc/release --notices $notices --output $payload --source $source
.\tools\Build-G321NativeInstaller.ps1 -AppZip $payload -AppZipSha256 (Get-FileHash $payload).Hash -InstallerSource $source -Output target/G321-Control-Setup-test-win-x64.exe
```

작업 트리의 변경을 포함한 시험 빌드에는 커밋 해시 뒤에 `-local`을 붙입니다. 개발용 ZIP과 단일 설치 EXE를 만들며, 설치하거나 배포하지 않습니다.

## 참고 자료

| 자료 | 참고한 내용 |
| --- | --- |
| [gleyssonsc/g321-studio](https://github.com/gleyssonsc/g321-studio/tree/98ef2502a1f2497be98482b172b3844690488a34) | G321 배터리 요청·응답 형식과 Windows APO 구성 |
| [G321 Studio의 APO 안내](https://github.com/gleyssonsc/g321-studio/blob/main/apo/README.md) | 기존 G321 출력에 사용자 모드 오디오 효과를 등록한 사례. Windows 11의 일반 재생 결과는 해당 프로젝트의 확인이며 G321 Control의 검증 결과가 아니다. |
| [ferloom/Wireless-Device-Battery-Monitor](https://github.com/ferloom/Wireless-Device-Battery-Monitor/blob/9bca3e2654595ed29108fcdffdee7c106a458d87/src/drivers/logitech_g321.rs) | 배터리 조회에 사용하는 G321 HID 인터페이스 확인 |
| [MilcioSSQ/eq](https://github.com/MilcioSSQ/eq/tree/5e294b506ea13be1489310fcd67f397739d38eb0) | Bass Boost, Talking, Gaming의 프리셋 값. [출처와 라이선스](preset/SOURCES.md)에 변환 기준을 기록했다. |
| [Spotify EQ 안내](https://support.spotify.com/kr-en/article/equalizer/) | 필터 종류보다 주파수별 조절을 먼저 보여 주는 화면 구성 |
