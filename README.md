# G321 Control

Logitech G321 LIGHTSPEED의 배터리 잔량을 확인하고 재생음의 EQ를 조절하는 Windows 앱입니다. Logitech 공식 앱은 아닙니다.

## 설치하고 열기

Windows 10 22H2 또는 Windows 11 24H2·25H2(x64)와 G321 LIGHTSPEED USB 수신기가 필요합니다.

1. 수신기를 연결하고 [GitHub Releases](https://github.com/0707soo/Logitech-G321/releases)에서 Windows x64 설치 EXE를 받으세요.
2. EXE를 실행한 뒤 **설치 전 확인**으로 설치 파일을 확인하세요. 같은 EXE에서 **설치 / 업데이트**를 선택하면 새로 설치하거나 호환되는 버전을 업데이트할 수 있습니다.
3. 바로 가기를 지원하는 버전으로 설치하거나 업데이트하면 시작 메뉴와 바탕 화면에 **G321 Control**이 추가됩니다. EXE 시험판은 `preview.10`까지 바로 가기를 자동으로 만들지 않습니다. 이 경우 `%ProgramFiles%\G321 Control\App\g321-control-gui.exe`를 직접 열 수 있습니다.

설치 EXE는 G321 USB 출력에 오디오 효과(APO)를 등록합니다. 별도 가상 오디오 장치나 PowerShell은 필요하지 않습니다. 설치 후 안내에 따라 Windows Audio 서비스만 다시 시작할 수 있습니다. PC 전체는 재부팅하지 않으며, 서비스가 재시작되는 동안 재생과 녹음이 잠시 끊깁니다.

업데이트·제거 방법과 지원 범위는 [EXE 설치 안내](package/NATIVE-SETUP.md)를 참고하세요. [WDK로 만든 서명 드라이버 패키지](package/DEPLOYMENT.md)와 설치 EXE를 하나의 G321 출력에 함께 사용하지 마세요.

## EQ 조절하기

1. **G321 Control**을 일반 권한으로 엽니다. 왼쪽에서 프리셋을 고르거나 오른쪽에서 60 Hz부터 15 kHz까지 조절합니다. 이 단계에서는 EQ 곡선만 바뀌며, 재생음에는 아직 적용되지 않습니다.
2. **실시간 적용 시작**을 누르고 Windows 권한 요청을 승인합니다. 그다음부터 프리셋을 고르거나 값을 바꾸면 현재 재생음에 반영됩니다. 필터의 주파수나 Q를 직접 바꾸려면 **고급 설정**을 엽니다.
3. 이후 편집을 재생음에 반영하지 않으려면 **자동 적용 중지**를 누릅니다. 마지막으로 적용한 EQ는 유지됩니다. EQ를 끄려면 자동 적용이 켜진 상태에서 `원음 (EQ 끔)`을 선택하세요.

앱을 열거나 수신기를 연결하는 것만으로는 EQ를 새로 적용하지 않습니다. 사용 중 수신기를 뺐다면 다시 연결한 후 **실시간 적용 시작**을 누르세요. `Default`는 모든 조절값이 0 dB인 프리셋입니다.

### 프리셋 저장과 옮기기

- 현재 EQ를 새 프리셋으로 만들려면 **새 프리셋 이름**에 이름을 입력하고 **프리셋 저장**을 누르세요. 같은 이름이 있으면 덮어쓰기에 앞서 확인합니다.
- 다른 PC로 옮기려면 **JSON 내보내기**와 **JSON 가져오기**를 사용하세요. 실시간 적용 중에 가져오면 재생음에도 반영됩니다. 가져온 프리셋을 내 목록에 남기려면 이름을 정한 뒤 **프리셋 저장**을 누르세요.
- **고급 설정**에서 필터를 최대 32개까지 추가할 수 있습니다. 간편 설정에서는 주파수순으로 10개씩 표시하며 **이전**과 **다음**으로 이동합니다. EQ 곡선과 출력에는 모든 페이지의 활성 필터가 반영됩니다.
- JSON 파일을 여러 개 추가하려면 `%LOCALAPPDATA%\G321 Control\preset`에 넣고 **목록 새로 고침**을 누르세요. AutoEQ ParametricEQ 텍스트도 가져올 수 있습니다(64 KiB 이하, 필터 최대 32개).

**이 PC에 저장**은 다음에 앱을 열 때 불러올 편집값을 저장합니다. 이름이 붙은 새 프리셋을 만드는 기능은 아닙니다.

**이 PC: 읽기 전용**이 표시되면 읽을 수 있는 프리셋을 내보내세요. 앱을 닫은 뒤 `%LOCALAPPDATA%\G321 Control\presets.json`의 이름을 바꿔 원본을 보관하고, 앱을 다시 열어 JSON을 가져온 뒤 새 이름으로 저장하세요.

## 배터리 확인하기

앱 창과 설치 바로 가기에는 Windows 기본 오디오 아이콘을 사용합니다. 배터리 잔량은 창 위쪽과 작업 표시줄 알림 영역에 따로 표시됩니다. `×`는 수신기가 연결되지 않았다는 뜻이고, `?`는 잔량을 확인할 수 없다는 뜻입니다. 창을 최소화해도 앱은 계속 실행됩니다. 알림 영역의 아이콘을 누르면 창이 다시 열립니다.

명령줄에서 잔량만 확인하려면 `g321-control.exe`가 있는 폴더에서 `.\g321-control.exe battery`를 실행하세요.

## 개발과 검증

- [배터리 조회 방식과 장치 식별](DEVICE_PROTOCOL.md)
- [개발 기록과 검증 범위](MILESTONES.md)
- [APO 빌드·서명·설치·제거 안내](package/DEPLOYMENT.md)

소스 빌드에는 Rust MSVC 도구 체인, Visual C++ Build Tools와 Windows SDK가 필요합니다. Microsoft 서명 드라이버 패키지를 따로 만들 때는 Windows WDK도 필요합니다. 단일 설치 EXE를 만드는 데에는 WDK가 필요하지 않습니다.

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

작업 트리의 변경을 포함한 시험 빌드에는 커밋 해시 뒤에 `-local`을 붙입니다. 위 명령은 개발용 ZIP과 설치 EXE만 만듭니다. PC에 설치하거나 GitHub에 올리지 않습니다.

## 참고 자료

| 자료 | 참고한 내용 |
| --- | --- |
| [gleyssonsc/g321-studio](https://github.com/gleyssonsc/g321-studio/tree/98ef2502a1f2497be98482b172b3844690488a34) | G321 배터리 요청·응답 형식과 Windows APO 구성 |
| [G321 Studio의 APO 안내](https://github.com/gleyssonsc/g321-studio/blob/main/apo/README.md) | 기존 G321 출력에 사용자 모드 오디오 효과를 등록한 사례. Windows 11 재생 결과는 해당 프로젝트에서 확인한 것으로, G321 Control의 검증 결과는 아닙니다. |
| [ferloom/Wireless-Device-Battery-Monitor](https://github.com/ferloom/Wireless-Device-Battery-Monitor/blob/9bca3e2654595ed29108fcdffdee7c106a458d87/src/drivers/logitech_g321.rs) | 배터리 조회에 사용하는 G321 HID 인터페이스 확인 |
| [MilcioSSQ/eq](https://github.com/MilcioSSQ/eq/blob/5e294b506ea13be1489310fcd67f397739d38eb0/index.html#L354-L404) | Bass Boost, Talking, Gaming의 프리셋 값과 [변환 기준 및 라이선스](preset/SOURCES.md) |
| [Spotify EQ 안내](https://support.spotify.com/kr-en/article/equalizer/) | 필터 종류보다 주파수별 조절을 먼저 보여 주는 화면 구성 |
| [ASIO4ALL 사용 설명서](https://asio4all.org/help/instruction-manual/) | 기본 화면과 고급 설정을 나누는 방식 |
| [Focusrite 오디오 설정 안내](https://support.focusrite.com/hc/en-gb/articles/208814065-How-to-change-the-sample-rate-and-buffer-size-on-Windows) | 관련 조작을 같은 영역에 정돈하는 제어판 구성 |
