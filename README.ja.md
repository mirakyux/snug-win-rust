<div align="center">

<img src="crates/snug-app/assets/snugwin-logo.png" width="112" alt="Snug のアイコン">

# Snug for Windows

[简体中文](README.md) · [English](README.en.md) · **日本語**

**パソコンで開いていたウィンドウを、そのままスマホで操作**

スマホ、タブレット、パソコンにそれぞれ専用の画面を用意できます。<br>
タッチ操作とデスクトップ操作 · アプリ一覧 · ウィンドウの位置を復元

[**UU Remote**](docs/remotes/uu/README.md)　·　試験対応：[CrossDesk](docs/remotes/crossdesk/README.md)　[AskLink](docs/remotes/asklink/README.md)　[RustDesk](docs/remotes/rustdesk/README.md)　[ToDesk](docs/remotes/todesk/README.md)　[Sunlogin](docs/remotes/sunlogin/README.md)

[![最新バージョン](https://img.shields.io/github/v/release/mirakyux/snug-win-rust?label=Release&color=blue)](https://github.com/mirakyux/snug-win-rust/releases/latest)
[![Windows x64](https://img.shields.io/badge/Windows-x64-245F9C)](#download)
[![MIT](https://img.shields.io/badge/License-MIT-238636)](LICENSE)

[**snug.exe をダウンロード**](https://github.com/mirakyux/snug-win-rust/releases/latest/download/snug.exe) · [使い始める](#quick-start) · [利用ガイド（中国語）](docs/guide/usage.md)

[画面](#screens) · [モード](#modes) · [タッチ](#touch) · [デスクトップ](#desktop) · [切断と復元](#isolation) · [制限事項](#limits) · [開発](#development)

<picture>
  <source media="(max-width: 560px)" srcset="docs/images/window-to-phone-mobile-ja.png">
  <img src="docs/images/window-to-phone-ja.png" width="92%" alt="Snug の「起動中」で Chrome の「週末ハイクの準備」をタップし、スマホでチェックリストの続きを確認する様子">
</picture>

</div>

Snug は**リモートで操作したい Windows パソコン**にインストールします。手元の端末の縦横比に合わせて仮想ディスプレイを作成し、選んだウィンドウをそこに移します。画面や入力の転送には、お使いのリモート操作アプリを利用します。

| 日付 | お知らせ |
| :--- | :--- |
| **2026‑12‑30** | UI デザインシステムを統一しました。ボタン、タブ、入力欄、カードの間隔と階層を揃え、検索文字の位置を修正し、重複する説明を整理しました。`Ctrl/Cmd+K` でコマンドパレットを開けます。 |
| **2026‑12‑25** | 上流 v2.16.5 に追従しました。リモートのツールバーを隠した後に[画面全体に合わせる](docs/guide/usage.md#设置屏幕)を選べ、ToDesk にも対応します。縦向きの推奨比率は最大 3:1 です。 |
| **2026‑12‑21** | [表示言語](#language)を日本語、英語、簡体字中国語から選べるようになりました。仮想画面の追加や削除で物理モニター間をマウスポインターが移動できなくなった場合、ほかのモニターへの移動を妨げない範囲で[配置の復元を試みます](docs/architecture/display-parity.md#加撤屏后恢复鼠标通路)。 |
| **2026‑12‑15** | [スマホ画面の拡大率](docs/guide/usage.md#缩放和字号)に対応しました。設定画面が真っ白になったときは、通知領域から[設定ウィンドウを作り直せます](docs/guide/limitations.md#排查桌面设置白屏)。 |
| **2026‑12‑10** | [画面ごとに短縮名](docs/guide/multi-screen.md#配置屏幕)を設定し、接続先の一覧でスマホ用とタブレット用の画面を見分けられるようになりました。 |

[お知らせ一覧](docs/guide/announcements.md) · [変更履歴](CHANGELOG.md) · [対応機能と制限事項](docs/development/macos-feature-gaps.md)（いずれも中国語）

<a id="download"></a>

## 📥 ダウンロード

| Windows x64 | 内容 |
| :--- | :--- |
| [**snug.exe**](https://github.com/mirakyux/snug-win-rust/releases/latest/download/snug.exe) | 推奨。仮想ディスプレイドライバーを内蔵し、このファイルだけで起動できます。 |
| [ZIP 版](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.30/Snug-v2026.12.30-win-x64-selfcontained.zip) | v2026.12.30 の更新用パッケージです。展開すると同じ `snug.exe` が入っています。 |
| [リリースノートと検証用ファイル](https://github.com/mirakyux/snug-win-rust/releases/tag/v2026.12.30) | SHA-256 チェックサム、公開証明書、ドライバー単体の ZIP を入手できます。 |

`snug.exe` は、`%LOCALAPPDATA%\Programs\Snug` など、現在のユーザーが書き込める場所に保存してください。手動で更新する場合は、通知領域のメニューから Snug を終了してからファイルを置き換えます。

**ドライバーと証明書。** v2026.12.30 には、ドライバー `0.4.0.15` とプロジェクトの公開証明書が含まれています。ダウンロードしたファイルの SHA-256 を `checksums.txt` と照合してください。初回のドライバーインストールでは、管理者権限を許可した後、Snug が固定された証明書指紋を確認し、証明書をローカルコンピューターの「信頼されたルート証明機関」と「信頼された発行元」に登録してからドライバーをインストールします。この操作はパソコン全体の信頼設定を変更します。リリースページの証明書は手動修復や個別検証にも使えます。

`snug.exe` をダブルクリックし、Windows の管理者権限の確認画面で許可すると、必要に応じてドライバーがインストールされます。[初回インストールと証明書の確認](docs/guide/usage.md#下载与启动) · [旧版からの更新](docs/guide/usage.md#登录自启与更新)

<a id="quick-start"></a>

## 🚀 使い始める

1. **リモート操作アプリを用意します。** パソコンとスマホに同じリモート操作アプリをインストールします。[UU Remote（UU 远程）](https://uuyc.163.com/) を使う場合は、アカウントで仮想画面を選択できることを確認します。
2. **スマホ用の画面を有効にします。** Windows の通知領域にある Snug のアイコンをダブルクリックし、「画面」を開きます。「Snug スマホ画面」の「有効」にチェックを入れ、「画面の表示タイミング」で「接続時」を選びます。まずは縦向きの 1080 × 1920 で試せます。
3. **画面を選んでから、ウィンドウを開きます。** スマホからパソコンに接続し、**リモート操作アプリの画面一覧**で Snug の画面（通常は `snug1`）を選びます。Snug のアプリ一覧が表示されたら、「起動中」でウィンドウのタイトルをタップします。

<a id="language"></a>

### 表示言語を切り替える

パソコンでは「デスクトップ設定 → 一般 → 環境設定 → 言語」、スマホ画面では「設定 → 一般 → 外観 → 言語」を開き、**日本語**、**English**、**简体中文** のいずれかを選びます。変更はすぐに反映され、次回の起動時にも引き継がれます。

既定の「システム設定」では Windows の表示言語に従います。日本語の環境では日本語、中国語の環境では簡体字中国語、それ以外では英語で表示します。読み取り専用プレビューでは言語を変更できません。[言語設定の詳細（中国語）](docs/guide/usage.md#切换界面语言)

<a id="remotes"></a>

### 対応するリモート操作アプリ

UU Remote の接続検出は初期設定で有効です。それ以外のアプリでは、先に「デスクトップ設定 → 一般 → 環境設定」で該当する試験機能を有効にします。

| アプリ | 接続時のポイント |
| :--- | :--- |
| [UU Remote](docs/remotes/uu/README.md) | 接続後に Snug の画面を選びます。独立した拡張画面として設定済みの UU スーパー画面も使えます。 |
| [CrossDesk](docs/remotes/crossdesk/README.md) | スマホでマウスの絶対座標モードを選びます。新しい画面が見つからない場合は、Snug で「常時」に切り替えてから接続し直します。 |
| [AskLink](docs/remotes/asklink/README.md) | スマホでタッチ操作を選びます。初回接続時に新しい画面が一覧にない場合は、再接続してから選びます。 |
| [RustDesk](docs/remotes/rustdesk/README.md) | 通常版でも接続を検出できます。操作端末の表示領域のサイズを取得するには、Snug のビューポートプロトコルに対応した版が必要です。 |
| [ToDesk](docs/remotes/todesk/README.md) · [Sunlogin](docs/remotes/sunlogin/README.md) | 操作端末からリモートデスクトップを開きます。Snug は Windows 側のセッションの状態に応じて画面を作成します。 |

<a id="screens"></a>

## 📐 端末に合わせて画面を用意する

横長のデスクトップを縦向きのスマホに収めると、文字やボタンが小さくなります。スマホ専用の縦長の画面を追加すれば、パソコンのモニターの解像度はそのままで、スマホの画面を広く使えます。

| 端末 | おすすめの設定 | 初期モード |
| :--- | :--- | :--- |
| スマホ | 縦向きなら 1080 × 1920、横向きなら 1920 × 1080 | タッチ |
| タブレット | 画面の縦横比に近いプリセットを選ぶか、幅と高さを入力 | タッチ |
| パソコン | 操作する側の画面に合う横向きの解像度を選択 | デスクトップ |

### 画面を追加する

「デスクトップ設定 → 画面」で「＋」を押し、端末の種類と解像度を選んで「追加する」を押します。機種の指定は任意です。複数の画面を同時に使うには、「Windows の表示オプション」を開き、「有効な画面をすべて同時に表示」にチェックを入れます。最大 4 画面まで使えます。

<p align="center">
  <img src="docs/images/screens-ja.png" width="330" alt="スマホ画面の短縮名を Travel、タブレット画面の短縮名を Pad に設定した例"><br>
  <sub>短縮名を付けると、Windows でもリモート操作アプリでも画面を見分けられます。</sub>
</p>

### 解像度を変更する

画面の詳細でプリセットを選ぶか、幅と高さを入力します。操作端末の縦横比を使うには「リモートの比率を入力」を押します。リモートのツールバーを隠した場合は「画面全体に合わせる」も選べます。「未適用」のサイズを確認し、**「適用」** を押すと反映されます。縦向きと横向きの設定は別々に保存され、アプリを切り替えても解像度は変わりません。[機種や縦横比に合わせる](docs/guide/usage.md#设置屏幕)

### メイン画面に指定する

新しいウィンドウやシステム通知を手元の端末に優先して表示したい場合は、有効な Snug の画面を「Windows のメイン画面」に指定します。指定中は接続が切れてもその画面が残ります。パソコンに戻るときは、通知領域のメニューで「メイン画面を元に戻す」を選びます。[複数画面とメイン画面の復元](docs/guide/multi-screen.md#主屏与断开连接)

<a id="modes"></a>

## 🔀 操作モードを選ぶ

| | タッチ | デスクトップ |
| :--- | :--- | :--- |
| 操作方法 | 指で操作 | キーボード、マウス、タッチパッド |
| ウィンドウの配置 | 1 つずつ全画面に表示 | 複数のウィンドウを自由に配置 |
| アプリ一覧の開き方 | 画面下部のバーをタップ | 画面の左端から開く |
| 主な操作 | 長押しで選択、文字サイズの変更、スクリーンショット | 検索、切り替え、移動、まとめて復元 |

画面の詳細で「自動」「タッチ」「デスクトップ」から選びます。例えば、タブレットにキーボードをつないだら「デスクトップ」に切り替えられます。Snug はその画面のウィンドウを元の位置に戻してからモードを変更します。

<a id="touch"></a>

## ✋ タッチモード

<p align="center">
  <img src="docs/images/library-running-ja.png" width="330" alt="「起動中」の Chrome カードに「週末ハイクの準備」と「ピン」「新規ウィンドウ」「終了」のボタンが並ぶ。" valign="top">
  <img src="docs/images/library-all-ja.png" width="330" alt="「すべて」の先頭にピン留めした Excel、PowerPoint、Word、Access。" valign="top">
</p>

- **ウィンドウを探す。** 「起動中」でタイトルをタップします。アプリ名やウィンドウのタイトルのほか、中国語のピンインやその頭文字でも検索できます。「ピン」を押すと「すべて」の先頭に固定されます。
- **ウィンドウを切り替える。** 下部バーをタップするとアプリ一覧に戻ります。バーを横にスワイプすると、直前のウィンドウに切り替わります。一覧の左上をタップすると、現在のウィンドウに戻れます。
- **表示を大きくする。** QQ などで画面全体が小さい場合は、Windows でスマホ画面の拡大率を確認します。対応するターミナルやエディターの文字だけを大きくするには、下部バーの「文字」をタップします。[拡大率と文字サイズ](docs/guide/usage.md#缩放和字号)
- **文字を選択する・画面を撮影する。** 「操作」でタッチジェスチャーを有効にすると、長押ししてドラッグするだけで文字を選択できます。スクリーンショットボタンを表示して撮影すると、画像が Windows のクリップボードにコピーされます。プレビューの「切り抜き」で範囲を指定できます。[ジェスチャーの使い方](docs/guide/usage.md#触控手势)

<a id="desktop"></a>

## 🖥️ デスクトップモード

画面の左端からアプリ一覧を開きます。例えば、パソコンで使っていたブラウザーとエディターを並べるには、「起動中 → 別の画面」でそれぞれのウィンドウを選んで移動し、好きな位置に配置します。

| グループ | 選択したときの動作 |
| :--- | :--- |
| この画面 | そのウィンドウに切り替えます。「元の位置に戻す」で元の画面に戻せます。 |
| 別の画面 | 選んだウィンドウを現在の画面に移します。 |
| ウィンドウなし | アプリに新しいウィンドウを開くよう要求します。 |

検索結果は ↑ と ↓ で選び、Enter で確定します。Esc を押すと検索欄が空になり、もう一度押すと一覧が閉じます。作業が終わったら、「すべて戻す」でウィンドウをまとめて元の位置に戻せます。

<a id="compare"></a>

## 🆚 どの画面を使うか

| やりたいこと | 選び方 |
| :--- | :--- |
| パソコンのデスクトップをそのまま見る | リモート操作アプリでパソコンの物理モニターを選びます。 |
| 縦向きのスマホで 1 つのウィンドウを使う | Snug でスマホ画面を作り、タッチモードで全画面表示にします。 |
| 既存の UU スーパー画面を使う | 「既存の UU スーパー画面を使う」にチェックを入れ、Snug を再起動します。解像度と拡大率は UU が管理します。 |

<a id="isolation"></a>

## 🔒 切断後のウィンドウの扱い

「接続時」では、接続が切れるとしばらく再接続を待ちます。セッションが終了すると、Snug はウィンドウを元の位置に戻し、一時的に作成した画面を削除します。待たずに元に戻すには、パソコンの通知領域のメニューで「リモート接続を今すぐ終了」を選びます。

次回の接続までウィンドウを残しておきたい場合は、「常時」を選び、「切断後もウィンドウを仮想画面に残す」にチェックを入れます。[画面の切り替え、終了、復元](docs/guide/multi-screen.md)

<a id="limits"></a>

## 🚧 既知の制限事項

ドライバーの更新、モニターごとの拡大率の設定、Windows 10 との互換性、試験対応のリモート操作アプリについては、引き続き実機での検証が必要です。

[仮想画面が見つからない](docs/guide/limitations.md#看不到虚拟屏) · [設定画面が真っ白になる](docs/guide/limitations.md#排查桌面设置白屏) · [画面を作成できない](docs/guide/limitations.md#建屏失败) · [問題を報告する](https://github.com/mirakyux/snug-win-rust/issues)

<a id="development"></a>

## 🔧 開発

Windows x64 環境に Rust 1.95 以降、MSVC、Windows SDK を用意し、リポジトリのルートで次のコマンドを実行します。

```powershell
cargo test --workspace --locked
cargo build --release -p snug-app --locked
```

通常のビルドで生成される `target/release/snug.exe` にドライバーは含まれません。配布用の単体 EXE をビルドするには、ソースコードに対応する署名済みドライバーのアーカイブが必要です。開発には `dev`、リリースには `main` ブランチを使います。

[ドキュメント一覧](docs/README.md) · [仕組み](docs/architecture/how-it-works.md) · [開発ガイド](docs/development/README.md) · [リモート操作アプリの追加](docs/remotes/README.md) · [ビルドとリリース](docs/development/release.md)

<a id="uninstall"></a>

## 🧹 アンインストール

「サインイン時に管理者として起動」をオフにし、通知領域のメニューで「ウィンドウを元に戻して SnugWin を終了」を選びます。ウィンドウが元の位置に戻ったら `snug.exe` を削除します。設定、ログ、仮想ディスプレイドライバーは必要に応じて残せます。[停止と削除の手順](docs/guide/usage.md#停用和移除)

<a id="ports"></a>

## 🌐 コミュニティによる移植

この Windows 版は [Snug for macOS](https://github.com/zephyr4123/snug) と [nicocart/snug-win](https://github.com/nicocart/snug-win) を参考に、Rust と egui で実装しています。各プロジェクトは独立して開発、配布されています。

| プロジェクト | 対応環境・特徴 |
| :--- | :--- |
| [nicocart/snug-win](https://github.com/nicocart/snug-win) · [rizetngan/snug-for-windows](https://github.com/rizetngan/snug-for-windows) | Windows · C# / WPF |
| [skyvense/snug-sunlogin](https://github.com/skyvense/snug-sunlogin) | macOS / Windows · Sunlogin 対応 |
| [TangSY/rustdesk-snug](https://github.com/TangSY/rustdesk-snug) | macOS / Windows 開発版 · RustDesk 対応 |

<a id="license"></a>

## 📄 謝辞とライセンス

[UUyc-companion](https://github.com/aoyamashou/UUyc-companion)、[Snug](https://github.com/zephyr4123/snug)、各移植プロジェクトに貢献された皆様に感謝します。Windows 用の仮想ディスプレイドライバーは [virtual-display-rs](https://github.com/MolotovCherry/virtual-display-rs) をベースにしています。

[MIT ライセンス](LICENSE) · [サードパーティに関する表記](THIRD_PARTY_NOTICES.md)
