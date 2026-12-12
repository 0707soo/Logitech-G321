# G321 LIGHTSPEED 장치 분석

## 실제 장치 식별

2026-12-12 개발 PC에서 G321 실물을 연결해 Windows PnP와 hidapi로 확인한 결과다. USB 부모는 046D:0B39, MI_00은 G321 LIGHTSPEED 오디오 장치, MI_03은 HID 인터페이스다. Windows에 G321 재생 및 마이크 엔드포인트가 열거됐다.

| MI_03 컬렉션 | Usage Page / Usage | 용도 |
|---|---|---|
| COL01 | 000C / 0001 | Consumer Control, 조회 대상에서 제외 |
| COL02 | FF00 / 0212 | 배터리 조회 대상 |
| COL03 | FF0B / 0101 | 공급업체 정의, 명령 의미 미확인 |

앱은 VID/PID, MI, COL, Usage Page, Usage가 모두 일치하는 경로 하나만 열어 조회하고, 핸들을 연 뒤 식별 정보를 다시 검사한다.

## 배터리 한 번 읽기

1. 대상 컬렉션에 67바이트 Feature Report를 보낸다. 앞 세 바이트는 `24 2B 00`이며 나머지는 0이다.
2. 요청 전송이 끝난 뒤 최대 1초 동안 Input Report를 읽는다. 각각의 응답은 61바이트이며 배터리 응답의 헤더는 `27 2B 00 0B`다.
3. 0부터 세어 오프셋 14의 0~100 값을 배터리 백분율로 읽는다. 주소와 버전 필드는 저장하지 않는다. 헤더·길이·값이 다른 패킷은 무시한다.
4. 시간 초과는 수신기 발견 및 헤드셋 응답 미확인으로 표시한다. 전원 꺼짐, 거리 이탈, 일시적인 응답 지연을 이 결과만으로 구별할 수 없다.

당시 실기 시험에서 배터리 38% 응답을 확인했다. 충전 여부, 물리적 마이크 음소거, 전원 전환은 검증하지 않았다.

## HID Report Descriptor

`inspect`는 Windows의 전처리 데이터를 바탕으로 hidapi가 재구성한 COL02 디스크립터를 출력한다. 실기 시험에서 길이는 220바이트였다. USB 버스에서 원본 디스크립터를 캡처한 결과와 바이트 단위로 같다고 보장할 수 없다. 확인한 요약은 다음과 같다.

| 방향 | Report ID (hex) |
|---|---|
| Input | 27, 37, 3A, 3C, 3D |
| Output | 3A, 3D |
| Feature | 24, 34, 3A, 3B, 3D |

0x24는 8비트 × 66개와 ID 1바이트, 0x27은 8비트 × 60개와 ID 1바이트다. 다른 리포트 ID의 존재만으로 음소거, 하드웨어 EQ, DSP 또는 영구 저장 기능을 판정할 수 없다. 전체 데이터는 `inspect`로 확인할 수 있다.

## 오픈소스 비교

2026-12-12 GitHub에서 각 기본 브랜치의 HEAD를 확인했다. 프로토콜 형식과 설계만 참고해 CLI를 독립 구현했다.

- **G321 Studio** (`98ef250`, MIT). C# 코드가 67바이트 Feature 요청을 보내고 별도 입력 보고서에서 배터리 값을 읽는다. C++ DLL은 Initialize/APOProcess를 구현한다. PowerShell 설치기는 G321 USB 재생 엔드포인트를 검사하고 기존 효과 설정을 저장하며 복원 시 등록 상태를 비교한다. 오디오 서비스를 재시작하므로 실장치 분석에서 실행하지 않았다. MIT 코드 재사용 시 저작권 및 라이선스 고지를 보존해야 한다. [HID](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/LightspeedConnection.cs) · [APO](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/apo/G321AudioEffect.cpp) · [설치 및 복원](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/apo/Set-StudioAudioEffect.ps1) · [라이선스](https://github.com/gleyssonsc/g321-studio/blob/98ef2502a1f2497be98482b172b3844690488a34/LICENSE)
- **Wireless Device Battery Monitor** (`9bca3e2`, GPLv3 라이선스 파일). Rust 드라이버가 인터페이스 3의 FF00:0212로 요청을 제한한다. 배터리 응답 대기 시간을 제한하고 충전 상태를 추론하지 않는다. 코드 복사 없이 장치 조건과 응답 형식을 교차 확인했다. [드라이버](https://github.com/ferloom/Wireless-Device-Battery-Monitor/blob/9bca3e2654595ed29108fcdffdee7c106a458d87/src/drivers/logitech_g321.rs) · [라이선스](https://github.com/ferloom/Wireless-Device-Battery-Monitor/blob/9bca3e2654595ed29108fcdffdee7c106a458d87/LICENSE)

## Windows 오디오 처리

G321 하드웨어 EQ, 내부 DSP 제어, 비휘발성 저장은 미확인이다. 소프트웨어 EQ는 G321 USB 재생 엔드포인트 전용 Windows APO로 구현했다. Rust PEQ 코어는 저장된 설정으로 PCM을 처리하며, 필터 안정성과 합산 응답은 독립 시험에서 확인했다. 휴대용 시험판에는 APO가 포함되지 않는다. 실제 Windows 오디오 엔진을 통한 설치·재생 검증은 남아 있다. **Presence + Treble**은 실험용 설정이며 G321 실측 보정값은 아니다. [참고 청음 및 측정](https://www.lesnumeriques.com/casque-gaming-micro/logitech-g321-lightspeed-p77669/test.html)
