# GpuiSVN

[공식 웹사이트](https://stonesvn.github.io)

[English](README.md) | [简体中文](README.cn.md) | [繁體中文](README.zh-TW.md) | [日本語](README.ja.md) | 한국어

GpuiSVN은 MIT 라이선스로 공개된 Windows, macOS, Linux용 오픈소스 SVN 데스크톱 클라이언트입니다. "변경 확인 → Diff 검토 → 커밋 대상 선택" 흐름으로 일상 작업을 구성하며, 여러 작업 사본을 한 창에서 전환할 수 있습니다.

Rust와 GPUI로 네이티브 구현되었고 로컬 SVN CLI를 호출합니다. SVN 연동은 프레임워크에 독립적인 `crates/svn-core`에 모여 있으며 SVN의 중앙 집중식 버전 관리 모델을 유지합니다.

[설치 파일 다운로드](https://github.com/bjosong/GpuiSVN/releases) · [빠른 시작](QUICKSTART.md)

![GpuiSVN 애플리케이션 화면](docs/images/screenshots/ko-workspace-light.png)

화면은 가상의 프로젝트, 경로 및 Diff 데이터를 사용하며 실제 저장소나 개인 정보는 포함하지 않습니다. [다크 테마](docs/images/screenshots/ko-workspace-dark.png).

현재 정식 버전은 **1.3.1**입니다. [릴리스 노트](docs/releases/v1.3.1.md)를 확인하세요.

## 주요 기능

- **네이티브 크로스 플랫폼:** Windows, macOS, Linux에서 동일한 Rust/GPUI 애플리케이션을 사용합니다. MIT 라이선스 소스, 라이트/다크 테마, 중국어 간체와 영어 인터페이스를 제공합니다.
- **여러 작업 사본:** 사이드바에 연 작업 사본을 유지하고 언제든 전환합니다.
- **변경 검토:** 변경됨, 버전 관리 안 됨, 충돌, 누락 상태로 필터링하고 경로를 검색합니다. 파일을 선택하면 텍스트 Diff를 표시합니다.
- **선택 커밋:** Commit 페이지에서 파일별로 선택하고 전체 선택/해제한 뒤 메시지와 함께 커밋합니다.
- **체크아웃과 업데이트:** 저장소 URL과 로컬 폴더로 체크아웃합니다. 업데이트 전에 들어오는 리비전을 확인하고, 업데이트 후 변경된 파일을 검토합니다.
- **충돌 해결:** 텍스트, 속성, 트리 충돌을 검토합니다. 텍스트 충돌은 블록 단위로 병합하거나 파일 전체를 로컬/저장소 버전으로 선택하거나 앱에서 병합 결과를 편집할 수 있습니다.
- **로컬 스태시:** 변경한 파일을 패치로 저장하거나 버전 관리되지 않는 파일을 스냅샷한 뒤 나중에 복원하거나 삭제합니다.
- **속성과 blame:** 프로젝트 트리를 검색하고 리비전, 상태, 크기, 링크 대상을 확인하며 SVN 속성을 추가·편집·삭제합니다. Blame 페이지는 줄마다 리비전, 작성자, 내용을 보여 줍니다.
- **인증 프롬프트:** 앱에서 SVN 자격 증명을 입력하고 서버별로 구형 TLS와 인증서 예외를 기억합니다.

## Cornerstone 비교

GpuiSVN은 작업 사본 검토, 선택 커밋, 미완료 변경 저장을 중심으로 한 일상 작업에 적합합니다. 브랜치 병합과 이미지 Diff 비교에는 다른 SVN 도구가 필요합니다.

| 기능 | GpuiSVN 현재 구현 | Cornerstone 4 공식 설명 |
| --- | --- | --- |
| 플랫폼 | Windows, macOS, Linux | macOS |
| 작업 사본과 커밋 | 작업 공간 사이드바, 상태 필터, 파일 단위 선택 | 작업 사본 탐색, 커밋 시 Diff 검토 |
| 텍스트와 이미지 | 텍스트 Diff만 | 텍스트와 이미지 비교 |
| 기록 | 변경 경로가 있는 커밋 로그, 줄 단위 blame | Log, Timeline, 줄 단위 주석 |
| 미완료 변경 저장 | 파일 단위 패치 스태시와 버전 관리 안 됨 스냅샷 | Shelving, Checkpointing |
| 브랜치 병합 | Merge UI 없음 | 여러 병합 전략과 변경 미리보기 |

출처: [Cornerstone 기능 소개](https://cornerstone.assembla.com/)와 [Shelving/Checkpointing 안내](https://cornerstone.assembla.com/cornerstone/helpbook/pages/working/shelving.html), 확인 날짜 2026-10-17. 공개 문서와 현재 GpuiSVN 소스를 비교한 것이며 두 클라이언트의 성능 측정은 아닙니다.

GpuiSVN은 이미지 리비전 비교를 제공하지 않습니다. 로컬 스태시는 앱에 패치와 버전 관리되지 않는 파일 내용을 저장하는 방식이며 SVN 기본 Shelf와 호환되지 않고 Cornerstone식 버전별 Checkpoint도 제공하지 않습니다.

Switch와 일반 Merge는 계속 다른 SVN 클라이언트나 명령줄에서 수행한 뒤 GpuiSVN에서 새로 고쳐야 합니다.

## 설치

[GitHub Releases](https://github.com/bjosong/GpuiSVN/releases)에서 최신 버전을 다운로드하세요.

| 플랫폼 | 파일 |
| --- | --- |
| macOS(Apple Silicon) | `GpuiSVN_<version>_aarch64.dmg` |
| macOS(Intel) | `GpuiSVN_<version>_x64.dmg` |
| Windows x64 | `GpuiSVN_<version>_x64.zip`(포터블, 압축 해제 후 실행) |
| Linux x64 | `GpuiSVN_<version>_amd64.deb` 또는 `.tar.gz` |

macOS 버전은 서명되지 않았습니다. GpuiSVN을 응용 프로그램 폴더로 옮긴 후 첫 실행이 차단되면 시스템 설정 → 개인정보 보호 및 보안 → 그래도 열기에서 허용하세요. 회사에서 관리하는 Mac은 IT 관리자의 승인이 필요할 수 있습니다.

GpuiSVN은 SVN을 포함하지 않습니다. 먼저 SVN CLI를 설치하세요(예: macOS의 `brew install subversion`, Debian/Ubuntu의 `apt install subversion`, Windows의 SlikSVN). Linux 패키지는 배포판의 `subversion` 패키지에 의존합니다. Settings → SVN executable에서 감지된 경로를 확인하고 사용자 지정 실행 파일을 지정할 수 있습니다.

## 빠른 시작

1. GpuiSVN을 열고 로컬 작업 사본을 추가하거나 저장소를 체크아웃합니다.
2. 작업 공간에서 변경됨, 버전 관리 안 됨, 충돌, 누락 상태로 필터링하거나 검색창으로 경로를 찾습니다.
3. 파일을 선택해 Diff를 확인한 다음 Commit 페이지에서 파일을 선택하고 커밋합니다.
4. 커밋 전에 들어오는 리비전을 확인하고 Update를 실행하며 충돌을 먼저 해결합니다.

자세한 사용 방법은 [QUICKSTART.md](QUICKSTART.md)를 참고하세요.

## 속성과 blame

Properties 페이지는 프로젝트 트리와 재귀 검색을 제공합니다. 파일이나 디렉터리를 선택하면 리비전, 상태, 크기, 링크 대상이 표시되며 SVN 속성을 추가·편집·삭제할 수 있습니다. 속성 변경은 로컬에 보관되고 별도로 커밋해야 합니다.

Blame 페이지에서는 작업 사본 내 상대 경로(예: `src/main.rs`)를 입력하면 줄마다 리비전, 작성자, 내용을 보여 줍니다.

![가상 데이터를 사용한 속성 화면](docs/images/screenshots/ko-properties.png)

같은 가상 데이터의 속성 화면입니다. [다크 테마](docs/images/screenshots/ko-properties-dark.png).

## 로컬 개발

요구 사항:

- 최신 안정 버전 Rust 도구 체인
- SVN CLI 1.10 이상
- Linux에서는 `.github/workflows/ci.yml`에 나열된 X11/Wayland, Vulkan, 폰트 개발 패키지

```bash
cargo run --manifest-path gpui-app/Cargo.toml
cargo build --release --manifest-path gpui-app/Cargo.toml
```

변경 사항을 제출하기 전에 다음 명령을 실행하세요.

```bash
cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
cargo test --manifest-path crates/svn-core/Cargo.toml
cargo test --manifest-path gpui-app/Cargo.toml
```

통합 테스트에서 SVN을 실제로 실행하려면 `svn`과 `svnadmin`이 모두 필요합니다.

데스크톱 앱 빌드와 패키징에는 cargo와 `scripts/`의 스크립트를 사용합니다. Node.js 도구 체인은 필요하지 않습니다.

환경 설정과 문제 해결은 [SETUP.md](SETUP.md), 기여 지침은 [CONTRIBUTING.md](CONTRIBUTING.md)를 참고하세요.

## 프로젝트 구조

```text
gpui-app/src/           네이티브 GPUI 클라이언트(릴리스 버전)
  app.rs                애플리케이션 상태, 작업, 레이아웃
  views/                작업 공간, 커밋, 로그, 속성, 스태시, blame,
                        설정, 체크아웃, 업데이트 화면
crates/svn-core/
  src/svn/              프레임워크에 독립적인 SVN CLI 코어: 프로세스 실행,
                        인수 구성, 결과 파싱, 상태, 속성, 충돌
scripts/                패키징(macOS DMG, Linux deb/tar.gz, Windows zip)
.github/workflows/      Rust CI 및 릴리스 워크플로
```

## 설계 원칙

- **예측 가능성:** UI 작업은 가능한 한 명확한 SVN 명령에 대응합니다.
- **변경 전 검토:** 커밋하거나 되돌리기 전에 상태와 Diff를 먼저 표시합니다.
- **안전한 인수 경계:** `--`를 사용하여 파일 대상과 명령 옵션을 구분합니다.
- **명확한 피드백:** 오류에 원래 SVN 컨텍스트를 유지하여 진단하기 쉽게 합니다.

## 라이선스

[MIT](LICENSE)
