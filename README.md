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
