# G321 Control

Logitech G321 LIGHTSPEED의 배터리 잔량을 확인하고 EQ 프리셋을 편집하는 Windows 프로그램이다. Logitech 공식 프로그램은 아니다.

## 다운로드 및 실행

[GitHub Releases](https://github.com/0707soo/Logitech-G321/releases)에서 Windows x64 휴대용 ZIP을 받은 뒤, 한 폴더에 모두 풀고 `g321-control-gui.exe`를 실행한다. 설치나 관리자 권한은 필요 없다. 편집값과 개인 프리셋은 이 PC의 사용자 폴더에 저장된다. 시험 환경은 Windows 10 22H2 x64다.

**휴대용 시험판에는 Windows 오디오 효과(APO) 및 드라이버 설치 파일이 없다.** 배터리 확인, EQ 그래프 미리보기, 프리셋 편집·저장에 사용할 수 있다. APO를 별도로 설치하지 않은 PC에서는 이 프로그램으로 실제 재생음의 EQ를 바꿀 수 없다.

| 파일 | 용도 |
| --- | --- |
| `g321-control-gui.exe` | 배터리 표시와 EQ 편집 |
| `g321-control.exe` | PowerShell에서 `.\g321-control.exe battery`로 배터리 조회 |
| `preset/` | 기본 프리셋 JSON 5개 및 [출처·라이선스](preset/SOURCES.md) |
| `SHA256SUMS.txt`, `THIRD-PARTY-NOTICES.txt` | 파일 체크섬과 제3자 소프트웨어 고지 |

## 배터리와 트레이

- 창 위쪽과 작업 표시줄 알림 영역(트레이)에서 배터리 잔량을 확인한다. 트레이의 `×`는 수신기 미연결, `?`는 잔량을 확인할 수 없는 상태다. 숫자 `0`은 실제 0% 응답이다.
- 창을 최소화해도 2분마다 상태를 확인한다. 트레이 아이콘을 누르면 창이 다시 열리고, 창의 닫기 버튼이나 트레이 메뉴의 **종료**를 누르면 프로그램이 종료된다.
- 수신기를 연결하거나 분리하면 다시 조회한다. 표시가 갱신되지 않으면 **상태 새로 고침**을 누른다. 기기를 연결하지 않아도 프리셋을 편집할 수 있다.

## EQ와 프리셋

1. 프리셋을 선택하고 **선택 불러오기**를 누른다. 목록을 클릭하기만 하면 편집값은 바뀌지 않는다.
2. **고급 설정**에서 필터를 조정한다. 그래프는 48 kHz 기준의 예상 응답이다. **원래대로**는 불러온 프리셋 또는 마지막으로 저장한 개인 프리셋 값으로 돌아간다.
3. **이 PC에 편집값 저장**은 다음 실행 때 열릴 편집값만 저장한다. 별도 프리셋을 만들려면 **내 프리셋 이름**을 입력하고 **저장**을 누른다. 같은 이름을 사용하면 덮어쓰기 전에 확인한다.

**Default**는 필터 없이 EQ를 켜 둔 프리셋이고, **원음 (EQ 끔)**은 EQ 처리를 건너뛴다. 저장한 설정이 없는 상태에서 처음 열리는 값은 **Presence + Treble**이다. 설계값과 공개 프리셋의 출처는 [프리셋 안내](preset/SOURCES.md)에 있다.

### 가져오기, 내보내기, 저장 파일 복구

- JSON 파일은 실행 파일 옆 `preset` 폴더나 `%LOCALAPPDATA%\G321 Control\preset`에 넣고 **다시 검색**을 누른다. 파일 하나를 바로 열려면 **JSON 가져오기**를 사용한다. AutoEQ ParametricEQ 텍스트도 가져올 수 있다(64 KiB, 필터 10개 이내).
- **JSON 내보내기**는 현재 편집값을 별도 파일로 저장한다. 기존 파일은 덮어쓰지 않는다.
- **이 PC: 읽기 전용**은 내부 저장 파일을 정상적으로 읽지 못했다는 뜻이다. 읽을 수 있는 프리셋을 먼저 내보낸다. 편집값 저장을 다시 사용하려면 프로그램을 닫고 `%LOCALAPPDATA%\G321 Control\presets.json`의 이름을 바꿔 보관한 뒤, 앱을 다시 열어 내보낸 JSON을 가져온 뒤 이름을 지정해 저장한다.

### 실제 재생에 EQ를 적용하려면

**G321 출력에 설정 저장**은 별도로 검증·설치한 APO가 등록되어 있고, Windows에서 해당 장치의 설정을 쓸 권한이 있을 때만 사용할 수 있다. 출력 설정이 바뀌었다면 새로 고친 뒤 저장한다. **저장값과 일치**는 장치의 저장값을 확인했다는 뜻이다. 실제 반영은 Windows가 APO를 다시 초기화한 뒤에 이루어진다.

## 개발과 검증

- [APO 패키지 빌드·서명·시험 안내](package/DEPLOYMENT.md)
- [배터리 조회 방식과 장치 식별](DEVICE_PROTOCOL.md)
- [개발 기록과 검증 범위](MILESTONES.md)

소스에서 빌드하려면 Windows x64에 Rust MSVC 도구 체인, Visual C++ Build Tools와 Windows SDK를 준비한다. 처음에는 `cargo fetch --locked`로 의존성을 받는다. Windows SDK의 리소스 컴파일러가 필요하다.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo build --workspace --release --locked --offline --target x86_64-pc-windows-msvc --target-dir target
cargo test --workspace --release --locked --offline
.\tools\Test-Gui.ps1 -DeviceState Disconnected -Executable .\target\x86_64-pc-windows-msvc\release\g321-control-gui.exe
.\tools\Test-G321Package.ps1 -MockOnly
.\tools\Test-G321Recovery.ps1 -SelfTest
```

GUI 시험은 별도 설정 폴더를 쓰며 출력 설정은 변경하지 않는다. 모의 설치·복구 시험은 드라이버나 레지스트리를 변경하지 않는다.
