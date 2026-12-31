# 参考画像ビューア

Rust、egui、eframeで動くWindows x64・macOS arm64向けの参考画像ビューアです。[要件定義書](REQUIREMENTS.md)には今後実装する機能も含みます。

## 開発と動作確認

Rustのstableツールチェーンを用意し、リポジトリのルートで実行します。

```sh
cargo run --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

「画像ウィンドウを追加」で独立したウィンドウを開き、画像を選ぶかファイルをドロップします。スクロールで拡大・縮小、ドラッグで移動、ダブルクリックで全体表示に戻ります。タブを切り替えると、表示する画像の組み合わせが変わります。

## 機能を追加するとき

| 変更する内容 | 主な変更先 |
| --- | --- |
| タブの名前、選択、画像の所属 | `src/workspace.rs` |
| 表示倍率、カーソル基準の座標変換 | `src/transform.rs` |
| 対応形式、読み込み時の制限、向きの補正 | `src/images.rs` と `Cargo.toml` |
| 管理画面と子ウィンドウの連携 | `src/ui/mod.rs`、`src/ui/picture.rs` |
| 画像の描画とポインター操作 | `src/ui/canvas.rs` |

タブと座標計算はGUIを起動せずにテストできます。画像は別スレッドで展開し、ウィンドウIDを指定して結果を返します。閉じたウィンドウの読み込み結果は破棄します。

## GitHub Releasesへの配布

日常の開発は `main` から作成した `dev` で行います。リリース対象を `main` に取り込み、リモートの `main` に反映してから、そのコミットのバージョンタグをpushします。次は公開時の操作例です。

```sh
git fetch origin main
git tag -a v1.2.3 origin/main -m "v1.2.3"
git push origin refs/tags/v1.2.3
```

[リリースワークフロー](.github/workflows/release.yml)は、新しくpushされたタグのコミットが `origin/main` の履歴に含まれることを確認します。通常のブランチpush、`dev` だけにあるコミット、`v1.2.3-beta` などのタグでは公開しません。タグは先頭に余分なゼロのない3つの整数を使い、MSIのバージョン上限は各桁順に255、255、65535です。

両OSでテストとビルドに成功すると、タグ名と同名のリリースに次の2ファイルを添付します。Windowsの実行ファイルはMSIに格納します。

| 対象 | `v1.2.3` の場合の添付ファイル |
| --- | --- |
| macOS 14以降・Appleシリコン | `reference-viewer-v1.2.3-macos-arm64.pkg` |
| Windows 11・x64 | `reference-viewer-v1.2.3-windows-x64.msi` |

アプリのバージョン表示とインストーラーにはタグの数字部分を使います。開発時の表示には `Cargo.toml` のバージョンを使います。

公開にはGitHub Actionsの `GITHUB_TOKEN` を使い、公開ジョブだけに `contents: write` を付与します。現時点ではmacOSアプリにアドホック署名を行います。Developer ID署名・公証、Windowsの配布署名、F-07のアプリ内自動更新用署名は未設定です。
