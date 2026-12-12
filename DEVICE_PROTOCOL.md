# G321 LIGHTSPEED 장치 분석

배터리 잔량은 USB 수신기에서 읽습니다. EQ는 헤드셋 내부 설정을 바꾸는 대신 Windows에서 G321으로 보내는 소리를 처리합니다. 두 기능은 서로 다른 경로를 사용합니다.

## 수신기와 배터리 조회 대상

2026년 12월 12일 개발 PC에 G321을 연결하고 Windows PnP와 hidapi로 장치 구성을 확인했습니다. 수신기의 USB 식별자는 `046D:0B39`입니다. Windows는 `MI_00`을 오디오 장치로 인식하고 재생 장치와 마이크를 각각 표시했습니다. `MI_03`은 다음 세 컬렉션이 있는 HID 인터페이스입니다.

| 컬렉션 | Usage Page / Usage (16진수) | 확인한 용도 |
| --- | --- | --- |
| `COL01` | `000C / 0001` | 미디어 제어(Consumer Control). 배터리 조회에서 제외합니다. |
| `COL02` | `FF00 / 0212` | 배터리 잔량을 조회합니다. |
| `COL03` | `FF0B / 0101` | 제조사 정의 영역입니다. 명령의 용도는 확인하지 못했습니다. |

프로그램은 USB 식별자, 인터페이스, 컬렉션, Usage Page와 Usage가 모두 일치하는 경로가 하나일 때만 조회합니다. 경로를 연 뒤에도 장치 정보를 다시 확인합니다.

## 배터리 한 번 읽기

PowerShell에서 `.\g321-control.exe battery`를 실행합니다.

1. `COL02`에 67바이트의 Feature Report를 보냅니다. 처음 3바이트는 `24 2B 00`이며 나머지는 모두 0입니다.
2. 요청을 보낸 후 최대 1초 동안 Input Report를 읽습니다. 길이가 61바이트이고 처음 4바이트가 `27 2B 00 0B`인 응답만 사용합니다.
3. 15번째 바이트(오프셋 14)가 0에서 100 사이이면 이 값을 배터리 잔량(%)으로 표시합니다. 조건에 맞지 않는 응답은 무시하며, 주소와 버전 정보는 저장하지 않습니다.

수신기가 연결되어 있어도 유효한 응답이 없으면 잔량을 표시하지 않습니다. **응답이 없다는 것은 배터리가 0%라는 뜻이 아닙니다.** 전원이 꺼졌는지, 통신 범위를 벗어났는지, 응답이 늦은 것인지는 구별할 수 없습니다.

처음 시험한 헤드셋은 잔량 38%를 반환했습니다. 이 시험으로 충전 여부, 마이크의 물리적 음소거 상태, 전원을 켜고 끌 때의 동작까지 확인한 것은 아닙니다.

## HID 보고서 구조

`.\g321-control.exe inspect`는 Windows가 제공한 전처리 데이터를 바탕으로 hidapi가 재구성한 `COL02`의 HID Report Descriptor를 출력합니다. 당시 출력은 220바이트였습니다. USB 통신에서 원본을 직접 캡처한 결과는 아니므로 바이트 단위로 같다고 단정할 수 없습니다.

| 유형 | Report ID (16진수) |
| --- | --- |
| Input | `27`, `37`, `3A`, `3C`, `3D` |
| Output | `3A`, `3D` |
| Feature | `24`, `34`, `3A`, `3B`, `3D` |

배터리 요청 `0x24`는 ID 1바이트와 데이터 66바이트, 응답 `0x27`은 ID 1바이트와 데이터 60바이트로 구성됩니다. 나머지 ID만으로는 음소거, 하드웨어 EQ, 내부 DSP 제어, 설정 영구 저장 기능을 지원하는지 알 수 없습니다.

## 참고한 공개 프로젝트

2026년 12월 12일 다음 두 프로젝트의 코드를 비교했습니다. 링크는 당시 확인한 버전을 가리킵니다. 배터리 조회 프로그램은 통신 형식과 설계만 참고해 별도로 작성했습니다.

- **G321 Studio** (`98ef250`, MIT): C# 코드가 67바이트 요청을 보내고 별도 입력 보고서에서 배터리 잔량을 읽습니다. C++ DLL은 `Initialize`와 `APOProcess`를 구현합니다. 설치 스크립트는 G321 USB 재생 장치와 기존 효과 설정을 확인하고 복원 시 등록 상태를 비교합니다. 오디오 서비스를 다시 시작하는 스크립트여서 분석 중에는 실행하지 않았습니다. 코드를 재사용할 때는 저작권과 MIT 라이선스 고지를 유지해야 합니다. [HID](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/LightspeedConnection.cs) · [APO](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/apo/G321AudioEffect.cpp) · [설치 및 복원](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/apo/Set-StudioAudioEffect.ps1) · [라이선스](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/LICENSE)
- **Wireless Device Battery Monitor** (`9bca3e2`, GPLv3): Rust 코드가 인터페이스 3의 `FF00:0212`에만 요청을 보내며, 응답 대기 시간을 제한합니다. 잔량만으로 충전 상태를 판단하지 않습니다. 장치 식별 조건과 응답 형식을 대조했습니다. [드라이버](https://github.com/ferloom/Wireless-Device-Battery-Monitor/blob/9bca3e2654595ed29108fcdffdee7c106a458d87/src/drivers/logitech_g321.rs) · [라이선스](https://github.com/ferloom/Wireless-Device-Battery-Monitor/blob/9bca3e2654595ed29108fcdffdee7c106a458d87/LICENSE)

## Windows에서 EQ를 처리하는 방식

G321 Control은 G321 USB 재생 장치용 Windows 오디오 효과(APO)를 사용하도록 설계했습니다. Rust로 작성한 파라메트릭 EQ 엔진은 디지털 오디오 샘플(PCM)을 처리합니다. 독립 시험에서 필터의 안정성과 여러 필터를 합친 주파수 응답을 확인했습니다.

기존 휴대용 시험판에는 APO가 없습니다. Windows 오디오 엔진에서 새 APO가 실제로 실행되는지, 재생 중 설정을 바꾸면 소리에 반영되는지는 별도 검증이 필요합니다. 배터리 응답은 헤드셋 내부 EQ 기능을 확인한 근거가 아닙니다.

`Presence + Treble`은 실험용 프리셋이며 G321 측정값으로 만든 보정 설정이 아닙니다. [참고 청음 및 측정](https://www.lesnumeriques.com/casque-gaming-micro/logitech-g321-lightspeed-p77669/test.html)
