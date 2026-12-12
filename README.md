# G321 Control

Windows 10 22H2 x64용 Logitech G321 LIGHTSPEED 배터리 모니터와 파라메트릭 EQ 편집기다. GUI와 배터리 CLI는 압축을 풀고 일반 사용자 권한으로 실행할 수 있다. 이 배포본의 APO는 **미서명**이다. 현재 검증 범위는 GUI 편집과 독립 호스트의 PCM 처리까지다.

## 시작하기

1. ZIP 전체를 한 폴더에 풀고 **g321-control-gui.exe**를 실행한다. 첫 화면에서 배터리와 G321 재생 장치의 APO 등록 상태를 확인한다. 상태는 2분 간격으로 갱신되고 수동 새로 고침도 가능하다.
2. 필터를 선택해 주파수·게인·Q를 수정하고 **편집값 반영**을 누른다. 그래프는 프리앰프를 포함한 48 kHz 합산 응답을 표시한다. Bypass를 선택하면 그래프가 0 dB로 바뀐다.
3. 프리셋 이름을 입력해 저장한다. 편집값과 프리셋은 사용자별 `%LOCALAPPDATA%\G321 Control\presets.json`에 저장된다. 초기 명료도 프리셋은 청감 시험값이다. UTF-8 AutoEQ ParametricEQ 파일을 가져올 수 있다.

APO 미등록 상태에서는 **실제 출력 EQ 미적용**이라고 표시하며 장치 저장 버튼이 비활성화된다. 등록된 경우에만 1.1 APO용 설정을 G321 엔드포인트에 쓰고 다시 읽어 확인한다. APO는 초기화 시 해당 설정을 읽는다. GUI를 닫으면 편집기 프로세스가 종료된다.

| 배포 파일 | 용도 |
|---|---|
| g321-control-gui.exe | 한국어 네이티브 Win32 편집기 |
| g321-control.exe | PowerShell에서 `.\g321-control.exe battery`로 배터리 한 번 읽기, `inspect`로 대상 컬렉션 확인 |
| component, extension | APO DLL, 구성 요소 INF와 G321 전용 확장 INF, 각각의 미서명 CAT |
| Manage-G321.ps1 | `.\Manage-G321.ps1 -Action Plan`으로 대상과 서명 상태 확인. Install은 유효한 서명이 필요하다. |
| SHA256SUMS.txt, THIRD-PARTY-NOTICES.txt | ZIP 내부 파일 체크섬 및 의존성 고지 |

G321 하드웨어 EQ 및 내부 저장 지원은 미확인이다. Windows 효과 구성, 설치 전 백업·제거 경로, 서명 절차와 실출력 인수 시험은 [배포 안내](package/DEPLOYMENT.md)에 있다. 장치 분석은 [프로토콜 기록](DEVICE_PROTOCOL.md), 단계별 남은 검증은 [마일스톤](MILESTONES.md)을 참고한다.

## Release 실측

2026-12-12, Windows 10 Pro x64 22H2 빌드 19045.6466, AMD Ryzen 5 3600XT(논리 프로세서 12개), Rust/Cargo 1.100.1 MSVC. G HUB 에이전트·트레이·업데이터 실행 상태다. Cargo release 설정은 LTO, codegen-units=1, 심볼 제거, panic=abort다. 1 KiB는 1,024바이트, 1 MiB는 1,048,576바이트다.

| 배포 바이너리 | 바이트 | KiB |
|---|---:|---:|
| GUI EXE | 413,184 | 403.5 |
| 배터리 CLI EXE | 176,128 | 172.0 |
| APO DLL | 232,448 | 227.0 |

**GUI 유휴 상태.** G321을 연결하고 명료도 프리셋을 표시한 뒤 창을 열어 둔 채 125.69초 동안 125회 샘플링했다. 시작 시 조회는 측정 전에 끝냈고, 측정 구간에는 2분 자동 갱신 타이머가 포함된다. 프로세스 CPU 누적 시간은 **15.625 ms**, 논리 코어 하나를 100%로 환산한 평균은 **0.0124%**였다. 짧은 CPU 시간은 Windows 계수기의 시간 해상도에 영향을 받는다.

| 프로세스 메모리 | GUI 평균 (범위) | 독립 호스트 DLL 로드 전 | DLL 로드 직후 | 5밴드 준비·워밍업 후 |
|---|---:|---:|---:|---:|
| 작업 집합 | 11.80 MiB (11.79~11.88) | 5.06 MiB | 5.28 MiB | 7.69 MiB |
| Private Bytes | 54.23 MiB (54.19~54.28) | 1.13 MiB | 1.18 MiB | 1.58 MiB |

작업 집합은 상주 메모리이고 Private Bytes는 프로세스의 전용 커밋이다. DLL 로드 직후 증가량은 작업 집합 224 KiB, 전용 커밋 56 KiB였다. 워밍업 후 열에는 Core Audio, COM과 벤치마크 버퍼도 포함된다. 해당 호스트에서 콜백을 멈춘 10.012초 동안 프로세스 CPU 시간 증가분은 계수기 기준 0 ms였다.

**독립 APO 호스트의 DSP 처리 부하.** G321 믹스 형식인 48 kHz, 스테레오 float32, 256프레임(블록당 5,333.33 µs)에서 Release DLL의 APOProcess를 직접 호출했다. 250 Hz 신호 블록과 별도 입출력 버퍼를 재사용하고 512회 워밍업했다. 각 조건에서 512호출씩 2초 이상 측정했다. 아래 P95는 배치별 평균의 95백분위다. 스레드 CPU 부하는 처리한 오디오 길이에 대한 측정 스레드 CPU 시간 비율이다.

| 구성 | 콜백 수 | 평균 µs/블록 | 배치 P95 µs/블록 | 스레드 CPU 부하 |
|---|---:|---:|---:|---:|
| 명료도 5밴드 | 566,272 | 3.5342 | 3.8404 | 0.06622% |
| Bypass | 79,865,856 | 0.0249 | 0.0271 | 0.00047% |
| 활성 피크 필터 10개 | 250,368 | 8.0019 | 8.2973 | 0.14978% |

이 측정은 메모리 내 정상 신호를 연속 처리한 결과다. 실제 audiodg 부하, 개별 콜백의 최악 지연, 무음 전환, 드롭아웃과 청감은 포함하지 않는다.

## 검증 및 재현

소스 체크아웃에서 다음 명령을 실행한다. 일반 사용자는 ZIP의 EXE를 그대로 실행할 수 있다. GUI 회귀 시험은 별도 시험 설정 폴더를 사용한다.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo build --workspace --release --locked --offline
cargo test --workspace --release --locked --offline
.\tools\Test-Gui.ps1 -MeasureIdle
$backup = (& .\tools\Backup-G321.ps1 | Select-Object -Last 1).Path
$endpoint = (Get-Content -Raw (Join-Path $backup 'manifest.json') | ConvertFrom-Json).endpoint
.\tools\Test-G321Recovery.ps1 -Backup $backup
.\tools\Test-Apo.ps1 -Endpoint $endpoint -Benchmark
```

최초 빌드 전에 Cargo 의존성을 받아야 한다. APO 호스트는 설치된 MSVC의 /O2로 빌드한다. 패키지 빌더는 전체 Release 바이너리를 복사하고 WDK InfVerif /u와 Inf2Cat을 실행한다. 출력 ZIP은 target/packages 아래에 생성된다.

```powershell
.\tools\Build-G321Package.ps1 -InfVerif <InfVerif.exe 경로> -Inf2Cat <Inf2Cat.exe 경로>
.\tools\Test-G321Package.ps1 -Package <압축을 푼 패키지 경로>
```

Release 회귀에서 HID·PEQ·AutoEQ 테스트 9개, GUI의 편집·그래프·Bypass·프리셋 저장·삭제·재시작, 독립 호스트의 대상 격리를 검증했다. 실제 활성 장치 중 G321 재생 1개가 허용되고 타 출력 4개와 캡처 3개가 제외됐다. MSVC 링커는 COM 내보내기 두 개에 PRIVATE 지정 권고(LNK4104)를 출력했다. 두 심벌을 포함한 DLL은 독립 호스트에서 정상 로드됐다.

**미검증 항목**은 서명 패키지의 실제 PnP 설치·제거, 보호된 audiodg 로드, 실제 G321 출력 및 다른 장치의 음향 비교, 재부팅·재연결 복구다. G502의 물리 버튼·DPI 기능과 G HUB 미설치 환경도 별도 시험이 필요하다.
