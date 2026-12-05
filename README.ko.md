<h1 align="center">QuietNext</h1>

<p align="center">
  <b>로컬 우선, 네이티브로 빠른 노트와 지식 베이스</b><br>
  Rust + GPUI로 네이티브 렌더링되는 워크스페이스. 리치 텍스트 문서, Markdown, 데이터 테이블, 화이트보드, 캘린더, 알림을 한곳에 모아 모두 내 컴퓨터에 저장합니다.
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · 한국어
</p>

<p align="center">
  <a href="https://github.com/Luziboo-Code/QuietNext/releases/latest"><img src="https://img.shields.io/github/v/release/Luziboo-Code/QuietNext?label=release&color=2f6feb" alt="최신 릴리스"></a>
  <a href="https://github.com/Luziboo-Code/QuietNext/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Luziboo-Code/QuietNext/ci.yml?branch=main&label=CI" alt="CI 상태"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey" alt="Windows, macOS, Linux">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Luziboo-Code/QuietNext?color=green" alt="MIT 라이선스"></a>
</p>

---

## 소개

QuietNext는 **Rust + GPUI**로 네이티브 렌더링되는 로컬 우선 노트 앱입니다. 리치 텍스트 문서, Markdown, 데이터 테이블, 화이트보드, 캘린더, 알림이 하나의 워크스페이스를 공유하며, 모든 내용은 내 컴퓨터에 저장됩니다.

계정이 없고 기본적으로 네트워크에 연결하지 않으며 Electron이나 WebView를 쓰지 않습니다. 사이드바의 폴더는 디스크의 실제 폴더이고, 각 문서는 따로 백업하고 동기화할 수 있는 파일입니다.

## 기능

- **글쓰기**: 리치 텍스트와 Markdown 병행. 제목, 목록, 할 일, 인용, 콜아웃, 단 나누기, 표, 코드 블록, LaTeX 수식, 이미지, 첨부 파일, 커버를 지원합니다. Markdown 단축 입력과 `/` 삽입 메뉴.
- **AI 어시스턴트**: 오른쪽 패널에서 대화·다듬기·다시 쓰기. 현재 문서와 선택 영역을 인용하고 `SKILL.md` 스킬을 불러오며 답변을 커서 위치에 삽입합니다. 길이 한도에 닿으면 자동으로 이어서 씁니다.
- **매일**: 홈 도구 모음의 **매일** 버튼으로 하루 한 문장 또는 하루 한 편을 화면 가득 보여 줍니다. 내용은 설정 › 매일에서 조정합니다.
- **데이터 테이블**: 표, 보드, 갤러리, 타임라인 네 가지 보기. 사용자 정의 속성과 필드 형식, CSV 가져오기와 내보내기.
- **화이트보드**: Excalidraw 기반 보드. 페이지 안의 블록으로도, 독립된 `.excalidraw` 파일로도 사용합니다.
- **첨부 미리보기**: PDF는 Windows 내장 PDF 엔진으로 첫 페이지 전체를 렌더링하고, Office 문서는 시스템 썸네일을 씁니다.
- **정리와 동기화**: 실제 폴더와 중첩. WebDAV / S3 동기화(업로드, 다운로드, 양방향, 5분마다 자동). 충돌은 양쪽 유지, 이 컴퓨터 우선, 클라우드 우선, 최신 우선 중에서 고릅니다.
- **클라우드 덮어쓰기 / 이 컴퓨터 덮어쓰기**: 각각 이 라이브러리로 클라우드를, 또는 클라우드로 이 컴퓨터를 대체합니다. 둘 다 실행 전에 확인하고 백업합니다.
- **중복 문서 찾기**: 설정 › 문서 › 중복 문서에서 제목과 본문이 같은 문서를 찾아 그룹마다 가장 오래된 하나만 남기고 나머지는 휴지통으로 옮깁니다.
- **암호화, 무작위 열기, 캘린더, 다국어 UI, 기본 및 사용자 테마.**

## 다운로드

**https://github.com/Luziboo-Code/QuietNext/releases/latest**

| 플랫폼 | 패키지 | 요구 사항 |
|---|---|---|
| Windows x64 | `QuietNext-<version>-windows-x64-setup.exe` | Windows 10 1809 이상 |
| macOS | 소스에서 빌드 | macOS 13 이상 |
| Linux | 소스에서 빌드 | 최신 x86_64 데스크톱 |

## 데이터와 개인정보

- 기본 라이브러리는 `문서/QuietNext`에 있으며 첫 실행 때 바꿀 수 있습니다.
- 메타데이터, 버전 기록, 동기화 설정은 라이브러리의 `.quiet/`에 저장됩니다.
- 추적 기능이 없고 문서를 업로드하지 않습니다.
- WebDAV / S3 자격 증명은 이 컴퓨터에만 저장됩니다.

## 개발

```sh
git clone https://github.com/Luziboo-Code/QuietNext.git
cd QuietNext
cargo build --release --bin QuietNext
```

```sh
scripts/check.sh
cargo test --bin QuietNext
cargo clippy --all-targets -- -D warnings
```

자세한 내용은 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)와 [CONTRIBUTING.md](CONTRIBUTING.md)를 보세요.

## 라이선스

코드는 [MIT](LICENSE) 라이선스입니다. 서드파티 코드, 글꼴, 아이콘은 [THIRD_PARTY.md](THIRD_PARTY.md)에 정리되어 있습니다. 일부 아이콘과 브랜드 자산은 MIT 범위 밖이므로 재배포 전에 해당 문서를 읽어 주세요.

---

<p align="center">
  <sub>QuietNext · local-first notes, structured data and visual thinking.</sub>
</p>
