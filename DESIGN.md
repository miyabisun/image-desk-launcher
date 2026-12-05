---
version: alpha
name: Sumi / image-desk-launcher
description: image-desk を Windows で導入・起動するランチャーの窓の意匠。Sumi と Kinari を使う。
colors:
  primary: "#9a6a00"
  accent: "#9a6a00"
  accent-hover: "#825900"
  on-accent: "#fffdf8"
  accent-subtle: "rgba(154, 106, 0, 0.10)"
  surface: "#faf6ef"
  surface-raised: "#fffdf8"
  on-surface: "#3a2f28"
  muted: "#6f6257"
  border: "#e3d9c9"
  danger: "#9c2b1d"
  danger-subtle: "#f9e9e4"
  hover-1: "rgba(154, 106, 0, 0.10)"
  ok: "#2a9d6e"
typography:
  title:
    fontFamily: OS の UI フォント
    fontSize: 17px
    fontWeight: 600
    lineHeight: 1.3
  body:
    fontFamily: OS の UI フォント
    fontSize: 16px
    fontWeight: 400
    lineHeight: 1.5
  label:
    fontFamily: OS の UI フォント
    fontSize: 15px
    fontWeight: 500
    lineHeight: 1.2
  body-sm:
    fontFamily: OS の UI フォント
    fontSize: 14px
    fontWeight: 400
    lineHeight: 1.5
rounded:
  sm: 6px
  full: 9999px
spacing:
  sp-1: 4px
  sp-2: 8px
  sp-3: 12px
  sp-4: 16px
  sp-5: 24px
components:
  header-bar:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.on-surface}"
    height: 44px
  card:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.on-surface}"
    rounded: "{rounded.sm}"
    padding: 16px
  button-primary:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.on-accent}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: 8px
  button-secondary:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.on-surface}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: 8px
  button-destructive:
    backgroundColor: "{colors.danger-subtle}"
    textColor: "{colors.danger}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: 8px
  button-hover:
    backgroundColor: "{colors.hover-1}"
  choice-chosen:
    backgroundColor: "{colors.accent-subtle}"
    rounded: "{rounded.sm}"
    padding: 8px
  text-field:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.on-surface}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: 8px
  number-field:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.on-surface}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    width: 96px
  switch-on:
    backgroundColor: "{colors.accent}"
    rounded: "{rounded.full}"
    width: 36px
    height: 20px
  lamp-running:
    backgroundColor: "{colors.ok}"
    rounded: "{rounded.full}"
    size: 10px
  progress:
    backgroundColor: "{colors.border}"
    rounded: "{rounded.sm}"
    height: 8px
  progress-done:
    backgroundColor: "{colors.accent}"
    rounded: "{rounded.sm}"
    height: 8px
  scrollbar-thumb:
    backgroundColor: "{colors.muted}"
    rounded: "{rounded.sm}"
    width: 6px
  log-box:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.muted}"
    typography: "{typography.body-sm}"
    rounded: "{rounded.sm}"
    height: 184px
  note:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.muted}"
    typography: "{typography.body-sm}"
  trouble:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.danger}"
    typography: "{typography.body-sm}"
---

# image-desk-launcher

## Overview

Windows で ComfyUI・モデル・image-desk のサーバーを導入・起動・更新するネイティブ窓（純 Rust + GPUI、WebView なし）の意匠規則を定める。
主役は現在の稼働状態と次の一手であり、不要な常設説明・無効ボタンの羅列を避ける。
色・余白・角丸・文字役割の値は `src/ui/theme.rs` に集約し、本書と同期して維持する。

## Colors

暗色は Sumi、明色は Kinari とする。Sumi から設計し、両テーマでコントラスト（通常文字 4.5:1 以上、境界・UI 部品 3:1 以上）を満たす。frontmatter は Kinari の値を持つ。

| 役割 | Kinari | Sumi |
|---|---|---|
| surface | #faf6ef | #191919 |
| surface-raised | #fffdf8 | #232323 |
| on-surface | #3a2f28 | #e6e6e6 |
| muted | #6f6257 | #9a9a9a |
| border | #e3d9c9 | #333333 |
| accent / primary | #9a6a00 | #e0a800 |
| accent-hover | #825900 | #c99700 |
| on-accent | #fffdf8 | #191919 |
| accent-subtle | rgba(154,106,0,.10) | rgba(224,168,0,.15) |
| danger | #9c2b1d | #ff6b6b |
| danger-subtle | #f9e9e4 | #3a1a1a |
| hover-1 | rgba(154,106,0,.10) | #333333 |
| ok | #2a9d6e | #4dd6a1 |

- `primary` は lint 用に `accent` と同値を持つ。製品側の色名は `accent` を使う。
- 背景・補助情報・通常操作は無彩色を基本とし、ホバーには `hover-1` を使う（`accent-subtle` を流用しない）。
- `accent` は画面唯一の Primary 操作、選択中タブ・選択肢、オンのスイッチ、進捗バー、キーボードフォーカスに使う。
- `danger` は失敗と破壊操作確認に、`ok` はプログラムが正常応答している状態表示のみに使う。
- 色の意味は必ず文字・形・アクセシビリティ属性と併用する。

## Typography

- 書体は OS の UI フォント（Windows は `Yu Gothic UI`）を使い、Web フォントを持ち込まない。
- サイズ役割は frontmatter の 4 種（`title` 17px / `body` 16px / `label` 15px / `body-sm` 14px）のみとし、独自のサイズを増やさない。
- 容量・ポート番号・バージョン・経過時間など数値比較が起きる箇所は `tnum`（等幅数字）を適用する。

## Layout

- 最上部に高さ 44px の 1 行固定ヘッダーを置き、左にタブ（ホーム / モデル / 設定）、右に稼働ドットと短い要約を並べる。狭幅（440px 未満）では要約文字を隠してドットのみとし、1 行を維持する。
- 更新通知バナーは行動または結果確認が必要な間だけ本文最上部に出し、通常時は常設しない。
- 本文は左右 16px 余白の 1 列とし、セクション・カード間を 16px〜24px、カード内要素間を 12px で統一する。
- `モデル` タブは絞り込み・空き容量バー、カタログ管理カード、機能セットカード（定義時）、モデルファミリ別カード、ControlNet カード、道具カードの順に並べる。
- 最小窓サイズ（360×300）でもすべての操作部品が左右 16px の余白内に収まる。

## Elevation & Depth

- 階層は面の濃淡（`surface` / `surface-raised`）と 1px 境界（`border`）で示し、ドロップシャドウを使わない。
- 重ねる面（モーダル・ドロップダウン）を作らず、確認パネルやログ枠はカード内へインライン展開する。
- キーボードフォーカスは `focus_visible` で境界色（またはタブの背景）を明確に変え、ポインタ操作時には残さない。

## Shapes

- 角丸は 6px（`sm`）に統一する。円（`full`）は状態ドットとスイッチの溝・つまみにだけ使う。

## Components

- **ボタン 4 階層**:
  - **Primary**: `accent` 塗り＋`on-accent` 文字。画面ごとに最大 1 つ（進行中・一覧各行には置かない）。
  - **Secondary**: `surface-raised` 面＋1px `border` 枠＋`on-surface` 文字。
  - **Quiet**: 透明背景・枠なし・`muted` 文字（hover で `hover-1`＋`on-surface`）。ログ開閉や低頻度入口に使う。
  - **Destructive**: `danger-subtle` 面＋1px `danger` 枠＋`danger` 文字。削除・上書き・アンインストールの確認実行ボタンに使う。
  - 無効状態は不透明度のみに頼らず、`surface` 面・低コントラスト文字・非対話を併用する。
- **タブ**: 太字切替で幅ズレを起こさず、`medium` 固定＋選択時 `accent` 文字と下辺 2px 線で示す。
- **カードと区切り線**: `surface-raised`＋1px `border`＋6px 角丸＋16px 余白。一覧カード内の項目間は 1px `border` 区切り線で分ける。
- **状態ドット**: 直径 10px の丸で色（`ok` / `accent` / `danger` / `muted`）と塗り/輪の組で識別し、必ず状態名・`aria_label` を併記する。
- **入力欄・パス表示**: 入力欄には必ず可視ラベルを付け、フォーカス中は `accent` 枠にする。秘密の値は伏せ字にする。パスは省略せず折り返す。
- **進捗とログ**: 進捗は高さ 8px のバー＋文字補足。ログ枠は開閉式（最大高さ 184px、`surface` 面）とし、最下部追従とホイール境界制御を保つ。
- **カタログ管理カード**: 読み込み済みのカタログ見出しに、定義されているモデル・ControlNet・道具・機能セットの件数を表示する。
- **機能セットカード**: 各行は 2 段構成（1 段目にセット名・単一のライフサイクル排他ボタン［セットを導入 / 残りを導入 / 中止］・Quiet［内訳 / 閉じる］、2 段目に状態と容量要約）とし、導入中は高さ 8px の進捗バーと直近のログ行補足、中止中は無効状態の［中止中…］、失敗時は赤字のエラー文言とログ導線（`install.log` / `models.log`）、展開時はインライン内訳パネルを表示する。

## Verification

表示と操作は二層で検証する。

- **第 1 層**: `src/ui/tests.rs` でタブ遷移・操作・保存・キーボード到達・最小幅（360×300）での余白収まりを検証する。
- **第 2 層**: `cargo run --example screenshot -- DIR` で実レンダラー描画画像を生成し、明暗（Sumi / Kinari）・通常幅・最小幅・全タブ・代表状態を目視確認する。
