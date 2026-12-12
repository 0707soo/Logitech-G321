# G321 Control · preview.4 제거 복구

이 도구는 `preview.4` 설치에서 `Backups`의 제거 기록을 잃었거나 그 폴더의 권한 검사에서 제거가 중단됐을 때만 사용합니다. 다른 버전을 제거하거나 설치하지 않습니다.

1. G321 Control의 일반 창, 출력 창과 트레이 앱을 모두 종료합니다.
2. 설치 때 사용한 G321 LIGHTSPEED USB 수신기를 연결합니다.
3. 릴리스의 `G321-Control-Recover-Preview4-win-x64.exe`를 실행하고 **preview.4 제거**를 선택한 뒤 관리자 권한을 확인합니다.
4. 성공한 뒤 새 설치 EXE를 실행합니다. DLL이 사용 중이라는 메시지가 나오면 Windows를 다시 시작하고 제거 복구를 다시 실행합니다.

복구 도구는 원래 `preview.4`와 실제 프로그램 파일이 일치하는지 확인합니다. 제거 기록이 없으면 설치 당시 남긴 `App`과 `Direct`의 두 소유 기록, 설치 파일, 연결된 장치를 대조합니다. 증거가 일치하지 않으면 제거하지 않습니다.

`Backups` 폴더를 지우거나 권한을 직접 바꿀 필요가 없습니다. 개인 JSON 프리셋은 제거하지 않습니다.

## 개발자 빌드

`tools/Build-G321NativeInstaller.ps1`의 `-Preview4Recovery`는 `v0.1.0-preview.4` 태그의 원래 레지스트리 코드를 사용합니다. 입력값은 해당 버전을 만들 때 사용한 `v0.1.0-preview.3` 앱 ZIP과 그 SHA-256, `preview.4` 소스 커밋입니다. 일반 설치 EXE와 별도로 만드세요.
