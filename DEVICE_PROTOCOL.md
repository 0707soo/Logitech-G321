# G321 LIGHTSPEED 장치 식별과 배터리 조회

배터리 잔량은 USB 수신기에서 읽습니다. EQ는 Windows에서 G321으로 보내는 소리를 처리합니다. 배터리를 조회하거나 EQ를 조절해도 헤드셋 내부의 EQ 설정은 바뀌지 않습니다.

## USB 수신기 식별

2026년 12월 12일 개발 PC에서 Windows PnP와 hidapi로 확인한 수신기의 USB 식별자는 `046D:0B39`입니다. Windows는 `MI_00`을 오디오 장치로 인식하고 헤드폰 출력과 마이크 입력을 구분합니다. `MI_03`은 세 개의 컬렉션으로 구성된 HID 인터페이스입니다.

| 컬렉션 | Usage Page / Usage (16진수) | 용도 |
| --- | --- | --- |
| `COL01` | `000C / 0001` | 미디어 제어(Consumer Control) |
| `COL02` | `FF00 / 0212` | 배터리 잔량 조회 |
| `COL03` | `FF0B / 0101` | 제조사 정의 영역으로, 세부 용도는 확인하지 못했습니다. |

프로그램은 USB 식별자, 인터페이스, 컬렉션, Usage Page, Usage가 모두 일치하는 경로가 하나일 때만 배터리를 조회합니다. 경로를 연 뒤에도 장치 정보를 한 번 더 확인합니다.

## 배터리 잔량 읽기

`g321-control.exe`가 있는 폴더에서 PowerShell을 열고 `.\g321-control.exe battery`를 실행하세요.

1. 프로그램이 `COL02`로 67바이트의 Feature Report를 보냅니다. 처음 3바이트는 `24 2B 00`이며 나머지는 모두 0입니다.
2. 최대 1초 동안 Input Report를 읽습니다. 길이가 61바이트이고 처음 4바이트가 `27 2B 00 0B`인 응답만 사용합니다.
3. 15번째 바이트(오프셋 14)가 0~100이면 해당 값을 잔량(%)으로 표시합니다. 조건에 맞지 않는 응답은 무시하며 주소나 버전 정보는 저장하지 않습니다.

**응답이 없다고 해서 잔량이 0%인 것은 아닙니다.** 수신기가 연결돼 있어도 헤드셋 전원, 통신 거리, 응답 지연 중 어느 것이 원인인지는 구별할 수 없습니다. 유효한 응답이 없으면 잔량을 표시하지 않습니다.

첫 시험에서 확인한 잔량은 38%였습니다. 이 응답만으로는 충전 여부, 마이크의 물리적 음소거 상태, 전원을 켜고 끌 때의 동작을 알 수 없습니다.

## HID 보고서 구조

`.\g321-control.exe inspect`는 Windows의 전처리 데이터를 바탕으로 hidapi가 재구성한 `COL02`의 HID Report Descriptor를 출력합니다. 첫 시험에서 출력한 디스크립터는 220바이트였습니다. USB 통신에서 직접 캡처한 원본은 아닙니다.

| 유형 | Report ID (16진수) |
| --- | --- |
| Input | `27`, `37`, `3A`, `3C`, `3D` |
| Output | `3A`, `3D` |
| Feature | `24`, `34`, `3A`, `3B`, `3D` |

배터리 요청 `0x24`는 ID 1바이트와 데이터 66바이트, 응답 `0x27`은 ID 1바이트와 데이터 60바이트로 구성됩니다. 나머지 ID만으로는 음소거, 하드웨어 EQ, 내부 DSP 제어, 헤드셋에 설정을 저장하는 기능의 지원 여부를 판단할 수 없습니다.

## Windows에서 EQ를 처리하는 방식

설치형 G321 Control은 G321 USB 재생 장치에 Windows 오디오 효과(APO)를 등록합니다. Rust로 작성한 파라메트릭 EQ 엔진이 디지털 오디오 샘플(PCM)을 처리합니다. 휴대용 시험판에는 APO가 없습니다.

독립 시험에서는 필터의 안정성과 여러 필터를 합친 주파수 응답을 확인했습니다. 특정 PC의 실제 재생음에 EQ가 적용되는지는 [EQ 조절 방법](README.md)에 따라 같은 음원의 소리를 비교해 확인하세요. 등록 상태나 설정 저장 결과만으로는 판단할 수 없습니다.

`Presence + Treble`은 [실험용 프리셋](preset/SOURCES.md)입니다. [Les Numériques의 G321 청음·측정 리뷰](https://www.lesnumeriques.com/casque-gaming-micro/logitech-g321-lightspeed-p77669/test.html)는 참고 자료이며, 프리셋은 실측값을 바탕으로 만든 보정 설정이 아닙니다.

## 참고한 공개 프로젝트

2026년 12월 12일 아래 두 프로젝트의 코드에서 장치 식별 조건과 통신 형식을 대조했습니다. G321 Control의 배터리 조회 코드는 별도로 작성했습니다.

### G321 Studio (`98ef250`, MIT)

C# 코드는 67바이트 요청을 보내고 별도 입력 보고서에서 잔량을 읽습니다. C++ DLL은 `Initialize`와 `APOProcess`를 구현합니다. 설치 스크립트는 G321 출력과 기존 효과를 확인하고 복원할 때 등록 상태를 비교합니다. 오디오 서비스를 다시 시작하는 스크립트이므로 검토할 때 실행하지 않았습니다. 코드를 재사용할 때는 저작권 및 MIT 라이선스 고지를 유지해야 합니다.

[HID](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/LightspeedConnection.cs) · [APO](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/apo/G321AudioEffect.cpp) · [설치 및 복원](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/apo/Set-StudioAudioEffect.ps1) · [라이선스](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/LICENSE)

### Wireless Device Battery Monitor (`9bca3e2`, GPLv3)

Rust 코드는 인터페이스 3의 `FF00:0212`에만 요청을 보내고 응답 대기 시간을 제한합니다. 잔량만으로 충전 여부를 판단하지 않습니다.

[드라이버](https://github.com/ferloom/Wireless-Device-Battery-Monitor/blob/9bca3e2654595ed29108fcdffdee7c106a458d87/src/drivers/logitech_g321.rs) · [라이선스](https://github.com/ferloom/Wireless-Device-Battery-Monitor/blob/9bca3e2654595ed29108fcdffdee7c106a458d87/LICENSE)
