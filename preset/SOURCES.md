# EQ 프리셋 출처

- **Default**: EQ를 켠 상태에서 필터를 적용하지 않습니다. **원음 (EQ 끔)**은 EQ 처리 자체를 건너뜁니다.
- **Presence + Treble**: 저중음(250·500 Hz)을 줄이고, 2.5~4 kHz와 고음을 높입니다. 이 프로젝트에서 만든 실험용 설정입니다.

아래 세 가지는 [MilcioSSQ/eq의 공개 프리셋](https://github.com/MilcioSSQ/eq/blob/5e294b506ea13be1489310fcd67f397739d38eb0/index.html#L354-L404)을 JSON으로 옮긴 것입니다. Logitech 공식 설정이나 G321 실측 보정값은 아닙니다.

| 프리셋 | 소리의 변화 |
| --- | --- |
| Bass Boost | 저음을 강조하고 고음을 조금 낮춥니다. |
| Talking (원본: Spoken Word) | 저음을 줄이고 중음과 고음을 높여 말소리를 강조합니다. |
| Gaming | 저음과 고음을 함께 강조합니다. |

원본의 주파수와 게인 값은 그대로 유지했습니다. [Web Audio의 필터 특성](https://www.w3.org/TR/webaudio/#biquadfilternode)을 재현하기 위해 피크 필터는 Q를 1로, 저역과 고역의 셸프 필터는 약 0.7071로 설정했습니다. 세 프리셋은 프리앰프를 자동(`Auto`)으로 설정합니다. 필터가 소리를 키우는 만큼 전체 입력 레벨을 낮춰 여유를 두며, 피크를 직접 제한하는 리미터는 아닙니다.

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
