# EQ 프리셋 출처와 라이선스

이 프리셋은 음색을 조절하기 위한 설정입니다. Logitech의 공식 설정이나 G321 실측값을 바탕으로 한 보정 프로필은 아닙니다.

## 기본 설정과 실험용 프리셋

- `Default`는 EQ를 켜되 필터를 적용하지 않습니다. EQ 처리 자체를 건너뛰려면 `원음 (EQ 끔)`을 선택하세요.
- `Presence + Treble`은 저중음(250·500 Hz)을 줄이고 2.5~4 kHz 대역과 고음을 높입니다. 이 프로젝트에서 만든 실험용 설정입니다.

## 공개 프리셋을 변환한 설정

다음 세 가지는 [MilcioSSQ/eq의 공개 프리셋](https://github.com/MilcioSSQ/eq/blob/5e294b506ea13be1489310fcd67f397739d38eb0/index.html#L354-L404)을 JSON으로 옮긴 설정입니다.

| 프리셋 | 소리의 변화 |
| --- | --- |
| `Bass Boost` | 저음을 강조하고 고음을 조금 낮춥니다. |
| `Talking` (원래 이름: `Spoken Word`) | 저음을 줄이고 중음과 고음을 높여 말소리를 강조합니다. |
| `Gaming` | 저음과 고음을 함께 강조합니다. |

주파수와 게인은 원본과 같습니다. [Web Audio의 필터 특성](https://www.w3.org/TR/webaudio/#biquadfilternode)에 맞춰 피크 필터의 Q는 1, 저역·고역 셸프 필터의 Q는 약 0.7071로 설정했습니다.

세 프리셋 모두 프리앰프를 자동(`Auto`)으로 설정합니다. 필터 조합으로 특정 주파수의 음량이 커지면 전체 입력 레벨을 낮춰 여유를 확보합니다. 순간적으로 큰 소리를 직접 제한하는 리미터와는 다릅니다.

## 라이선스

위 세 프리셋을 재배포할 때는 아래 [원본 라이선스](https://github.com/MilcioSSQ/eq/blob/5e294b506ea13be1489310fcd67f397739d38eb0/LICENSE)를 함께 포함하세요.

```text
MIT License

Copyright (c) 2026 MilcioSSQ

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
