# G321 Control

Windows 10 22H2 x64용 Logitech G321 LIGHTSPEED 배터리 모니터와 파라메트릭 EQ 편집기다. GUI와 배터리 CLI는 압축을 풀고 일반 사용자 권한으로 실행할 수 있다. 이 배포본의 APO는 **미서명**이다. 이전 배포판에서 GUI 편집과 독립 호스트의 PCM 처리를 시험했다. 실제 G321 출력은 아직 검증하지 않았다.

## 시작하기

1. ZIP 전체를 한 폴더에 풀고 **g321-control-gui.exe**를 실행한다. 상단에서 배터리와 G321 재생 장치 상태를 확인한다. 헤드셋이 없어도 EQ를 편집하고 프리셋을 저장할 수 있다.
2. **프리셋**에서 원하는 항목을 고르고 **선택 불러오기**를 누른다. 목록에서 다른 항목을 클릭하기만 해서는 편집 중인 설정이 바뀌지 않는다.
3. **고급 설정**에서 주파수나 게인을 바꾸면 저장하지 않아도 48 kHz 기준 응답 그래프가 바뀐다. 그래프는 예상 동작을 보여 주며, 실제 헤드셋 소리를 실시간으로 바꾸지는 않는다.
4. 불러온 설정과 달라지면 프리셋 이름 옆에 **수정됨**이 표시된다. **원래대로**를 누르면 프리셋을 불러왔을 때의 값으로 돌아간다. 내 프리셋을 저장한 뒤에는 그 값이 기준이 된다. 이 버튼은 PC나 G321 출력에 이미 저장한 값을 바꾸지 않는다.

## 편집값 저장하기

- **이 PC에 편집값 저장**: 다음 실행 때 열릴 설정만 바꾼다. 불러온 프리셋은 바뀌지 않는다. 따라서 **수정됨**과 **이 PC: 저장됨**이 함께 표시될 수 있다.
- **내 프리셋 이름**: 이름을 입력하고 **저장**을 누르면 개인 프리셋을 만들고 다음 실행 때 열릴 설정도 저장한다. 기존 프리셋을 남기려면 새 이름을 쓴다. 같은 이름의 개인 프리셋은 덮어쓰기를 확인한 경우에만 바뀐다. 배포된 JSON 파일은 수정하지 않는다.
- **G321 출력에 설정 저장**: G321 재생 장치에 Windows 오디오 효과(APO)가 등록되어 있고, 앱에 출력 설정을 쓸 권한이 있어야 한다. 권한이 없더라도 일반 사용자로 EQ를 편집하고 PC에 저장할 수 있다. 출력 설정이 마지막 조회 이후 바뀌었다면 먼저 새로 고침한다. PC 저장과는 별개다. **저장값과 일치**는 현재 편집값이 출력 장치에 저장된 값과 같다는 뜻이다. Windows가 APO를 다시 초기화할 때 설정을 읽으므로 실제 소리에 반영됐다는 뜻은 아니다.

## 배터리와 연결 상태

- 작업 표시줄 알림 영역(트레이)의 숫자는 배터리 잔량(%)이다. 20% 이하면 아래 막대가 주황색으로 바뀐다. `×`는 수신기 미연결, `?`는 잔량을 확인할 수 없는 상태다.
- 창을 최소화해도 2분마다 상태를 확인한다. 트레이 아이콘을 클릭하면 창이 다시 열린다. 창의 닫기 버튼이나 트레이 메뉴의 **종료**를 누르면 프로그램이 종료된다.
- 수신기를 연결하거나 분리하면 상태를 다시 확인한다. 연결이 끊기면 G321 출력 저장이 비활성화되지만 PC에서 편집은 계속할 수 있다. 표시가 바뀌지 않으면 **상태 새로 고침**을 누른다.

## 프리셋 관리

- **Default**: EQ를 켠 채 필터를 모두 비운다. `원음 (EQ 끔)`은 EQ 처리를 건너뛴다.
- **Presence + Treble**: 저중음(250·500 Hz)을 줄이고, 2.5~4 kHz와 고음을 높인다.
- **Bass Boost**, **Talking**, **Gaming**: MilcioSSQ가 MIT 라이선스로 공개한 범용 프리셋을 옮긴 것이다. 세 프리셋 모두 프리앰프의 **자동 보정**을 켜 두었다. Logitech 공식 설정이나 G321 실측 보정값은 아니다. [프리셋별 특징과 출처](preset/SOURCES.md)
- JSON을 실행 파일 옆 `preset` 또는 `%LOCALAPPDATA%\G321 Control\preset`에 넣으면 실행 시 목록에 나타난다. 실행 중에 파일을 넣었다면 **다시 검색**을 누른다. 두 폴더에 같은 이름이 있어도 출처를 구분해 표시하며 형식이 잘못된 파일은 목록에서 제외하고 나머지는 그대로 불러온다.
- 개별 파일은 **JSON 가져오기**로 열고, 현재 편집값은 **JSON 내보내기**로 옮길 수 있다. 내보낼 때 기존 파일을 덮어쓰지 않으며, 앱의 내부 저장 파일과 같은 경로에는 저장할 수 없다. 파일 형식은 기본 프리셋과 같은 UTF-8 JSON이다. AutoEQ ParametricEQ 텍스트는 64 KiB 및 필터 10개 이내에서 가져올 수 있다.
- PC에 저장한 편집값과 내 프리셋은 `%LOCALAPPDATA%\G321 Control\presets.json`에 보관한다. 이전 버전의 파일도 그대로 읽는다. 파일에 문제가 생기면 **이 PC: 읽기 전용**으로 표시하고 원본을 덮어쓰지 않는다. 읽을 수 있는 프리셋을 JSON으로 내보낸 뒤, 저장을 다시 사용하려면 앱을 닫고 기존 `presets.json`의 이름을 바꿔 보관한다. 앱을 다시 열어 내보낸 JSON을 가져온다. 다른 PC로 옮기려면 내 프리셋을 불러와 **JSON 내보내기**를 사용한다.

| 배포 파일 | 용도 |
|---|---|
| g321-control-gui.exe | 한국어 네이티브 Win32 편집기 |
| g321-control.exe | PowerShell에서 `.\g321-control.exe battery`로 배터리 한 번 읽기, `inspect`로 대상 컬렉션 확인 |
| preset | EQ 프리셋 JSON 5개와 출처·라이선스 안내(SOURCES.md) |
| component, extension | APO DLL, 구성 요소 INF와 G321 전용 확장 INF, 각각의 미서명 CAT |
| Manage-G321.ps1 | `.\Manage-G321.ps1 -Action Plan`으로 대상과 서명 상태 확인. Install은 유효한 서명이 필요하다. |
| SHA256SUMS.txt, THIRD-PARTY-NOTICES.txt | ZIP 내부 파일 체크섬 및 의존성 고지 |

G321 하드웨어 EQ 및 내부 저장 지원은 미확인이다. Windows 효과 구성, 설치 전 백업·제거 경로, 서명 절차와 실출력 인수 시험은 [배포 안내](package/DEPLOYMENT.md)에 있다. 장치 분석은 [프로토콜 기록](DEVICE_PROTOCOL.md), 단계별 남은 검증은 [마일스톤](MILESTONES.md)을 참고한다.

## 이전 배포판 측정 (2026-12-12)

2026-12-12, Windows 10 Pro x64 22H2 빌드 19045.6466, AMD Ryzen 5 3600XT(논리 프로세서 12개), Rust/Cargo 1.100.1 MSVC. G HUB 에이전트·트레이·업데이터 실행 상태다. Cargo release 설정은 LTO, codegen-units=1, 심볼 제거, panic=abort다. 1 KiB는 1,024바이트, 1 MiB는 1,048,576바이트다.

| 배포 바이너리 | 바이트 | KiB |
|---|---:|---:|
| GUI EXE | 413,184 | 403.5 |
| 배터리 CLI EXE | 176,128 | 172.0 |
| APO DLL | 232,448 | 227.0 |

**GUI 유휴 상태.** G321을 연결하고 당시 ‘명료도’ 프리셋(현재 Presence + Treble)을 표시한 뒤 창을 열어 둔 채 125.69초 동안 125회 샘플링했다. 시작 시 조회는 측정 전에 끝냈고, 측정 구간에는 2분 자동 갱신 타이머가 포함된다. 프로세스 CPU 누적 시간은 **15.625 ms**, 논리 코어 하나를 100%로 환산한 평균은 **0.0124%**였다. 짧은 CPU 시간은 Windows 계수기의 시간 해상도에 영향을 받는다.

| 프로세스 메모리 | GUI 평균 (범위) | 독립 호스트 DLL 로드 전 | DLL 로드 직후 | 5밴드 준비·워밍업 후 |
|---|---:|---:|---:|---:|
| 작업 집합 | 11.80 MiB (11.79~11.88) | 5.06 MiB | 5.28 MiB | 7.69 MiB |
| Private Bytes | 54.23 MiB (54.19~54.28) | 1.13 MiB | 1.18 MiB | 1.58 MiB |

작업 집합은 상주 메모리이고 Private Bytes는 프로세스의 전용 커밋이다. DLL 로드 직후 증가량은 작업 집합 224 KiB, 전용 커밋 56 KiB였다. 워밍업 후 열에는 Core Audio, COM과 벤치마크 버퍼도 포함된다. 해당 호스트에서 콜백을 멈춘 10.012초 동안 프로세스 CPU 시간 증가분은 계수기 기준 0 ms였다.

**독립 APO 호스트의 DSP 처리 부하.** G321 믹스 형식인 48 kHz, 스테레오 float32, 256프레임(블록당 5,333.33 µs)에서 Release DLL의 APOProcess를 직접 호출했다. 250 Hz 신호 블록과 별도 입출력 버퍼를 재사용하고 512회 워밍업했다. 각 조건에서 512호출씩 2초 이상 측정했다. 아래 P95는 배치별 평균의 95백분위다. 스레드 CPU 부하는 처리한 오디오 길이에 대한 측정 스레드 CPU 시간 비율이다.

| 구성 | 콜백 수 | 평균 µs/블록 | 배치 P95 µs/블록 | 스레드 CPU 부하 |
|---|---:|---:|---:|---:|
| Presence + Treble 5밴드 | 566,272 | 3.5342 | 3.8404 | 0.06622% |
| Bypass | 79,865,856 | 0.0249 | 0.0271 | 0.00047% |
| 활성 피크 필터 10개 | 250,368 | 8.0019 | 8.2973 | 0.14978% |

이 측정은 메모리 내 정상 신호를 연속 처리한 결과다. 실제 audiodg 부하, 개별 콜백의 최악 지연, 무음 전환, 드롭아웃과 청감은 포함하지 않는다.

## 검증 및 재현

일반 사용자는 ZIP의 실행 파일을 그대로 사용한다. 아래 명령은 소스 코드에서 빌드하고 시험할 때 쓴다. GUI 시험은 임시 폴더에서 실행 파일과 프리셋 복사본을 사용하며, 사용자 설정 폴더도 분리한다. G321 출력에 설정을 쓰지 않는다. 다른 빌드를 시험하려면 `-Executable <실행 파일 경로>`를 추가한다.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo build --workspace --release --locked --offline --target x86_64-pc-windows-msvc --target-dir target
cargo test --workspace --release --locked --offline
.\tools\Test-Gui.ps1 -DeviceState Disconnected -Executable .\target\x86_64-pc-windows-msvc\release\g321-control-gui.exe
```

트레이 아이콘을 사용할 수 없는 환경에서는 일반 최소화와 복원을 확인하고 트레이 시험을 건너뛴다. 아이콘이 실제로 어떻게 보이는지와 우클릭 메뉴는 Windows에서 직접 확인한다. 유휴 자원 사용량도 측정하려면 `-MeasureIdle`을 추가한다.

다음 시험은 G321을 연결한 별도 환경에서만 실행한다.

```powershell
$backup = (& .\tools\Backup-G321.ps1 | Select-Object -Last 1).Path
$endpoint = (Get-Content -Raw (Join-Path $backup 'manifest.json') | ConvertFrom-Json).endpoint
.\tools\Test-G321Recovery.ps1 -Backup $backup
.\tools\Test-Apo.ps1 -Endpoint $endpoint -Benchmark -Dll .\target\x86_64-pc-windows-msvc\release\g321_apo.dll
```

최초 빌드 전에 Cargo 의존성을 받아야 한다. APO 호스트는 설치된 MSVC의 /O2로 빌드한다. 패키지 빌더는 전체 Release 바이너리를 복사하고 WDK InfVerif /u와 Inf2Cat을 실행한다. 출력 ZIP은 target/packages 아래에 생성된다.

```powershell
.\tools\Build-G321Package.ps1 -InfVerif <InfVerif.exe 경로> -Inf2Cat <Inf2Cat.exe 경로>
.\tools\Test-G321Package.ps1 -Package <압축을 푼 패키지 경로> -PresetsOnly
```

`-PresetsOnly`는 헤드셋 없이 프리셋 5개와 출처 문서의 SHA-256을 확인한다. `-ManifestOnly`는 압축을 푼 배포본의 전체 파일 목록과 체크섬을 확인한다. 이것만으로 패키지의 출처나 서명 신뢰가 확인되는 것은 아니다. 장치 없이 설치·제거 판단을 확인하려면 `Test-G321Package.ps1 -MockOnly`, PC의 레지스트리를 바꾸지 않고 복구 경로 변환을 확인하려면 `Test-G321Recovery.ps1 -SelfTest`를 사용한다. 전체 리허설은 별도 Windows 시험 환경에서만 진행한다.

이전 배포판 회귀에서 HID·PEQ·AutoEQ 테스트 9개, GUI의 편집·그래프·Bypass·프리셋 저장·삭제·재시작, 독립 호스트의 대상 격리를 검증했다. 실제 활성 장치 중 G321 재생 1개가 허용되고 타 출력 4개와 캡처 3개가 제외됐다. MSVC 링커는 COM 내보내기 두 개에 PRIVATE 지정 권고(LNK4104)를 출력했다. 두 심벌을 포함한 DLL은 독립 호스트에서 정상 로드됐다.

**미검증 항목**은 서명 패키지의 실제 PnP 설치·제거, 보호된 audiodg 로드, 실제 G321 출력 및 다른 장치의 음향 비교, 재부팅·재연결 복구다. G HUB 미설치 환경도 별도 시험이 필요하다.
