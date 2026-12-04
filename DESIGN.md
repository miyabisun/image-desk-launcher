---
version: alpha
name: Sumi / image-desk-launcher
description: image-desk を Windows で導入・起動するランチャーの窓の意匠。Sumi と Kinari を使う。
colors:
  primary: "#9a6a00"
  accent: "#9a6a00"
  accent-subtle: "rgba(154, 106, 0, 0.10)"
  surface: "#faf6ef"
  surface-raised: "#fffdf8"
  on-surface: "#3a2f28"
  muted: "#6f6257"
  border: "#e3d9c9"
  danger: "#9c2b1d"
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
  status-band:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.on-surface}"
    padding: 12px
  button:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.on-surface}"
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
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.on-surface}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: 8px
  number-field:
    backgroundColor: "{colors.surface-raised}"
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
    size: 12px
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
    backgroundColor: "{colors.surface-raised}"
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

Windows で ComfyUI・モデル・image-desk のサーバーを導入し、起動・停止し、ページをブラウザで開き、
自分とサーバーを更新する窓である。主役は動かすプログラムの状態と、次に押す操作とする。
説明は要る間だけ出し、済んだ後まで常設しない。

窓は純RustとGPUIで描くネイティブ窓で、WebViewを持たない。
本書は `rust-svelte-template` の共通原本から派生した image-desk の意匠を、この窓のために
単独で持つ。以後はこの製品が所有し、原本や image-desk のページの更新を自動で取り込まない。
色・余白・角丸・文字の役割の値は `src/ui/theme.rs` の一箇所に置き、本書と同時に変える。

## Colors

暗色はSumi、明色はKinariとする。Sumiから設計し、両方で検証する。frontmatterはKinariの値を持つ。

| 役割 | Kinari | Sumi |
|---|---|---|
| surface | #faf6ef | #191919 |
| surface-raised | #fffdf8 | #232323 |
| on-surface | #3a2f28 | #e6e6e6 |
| muted | #6f6257 | #9a9a9a |
| border | #e3d9c9 | #333333 |
| accent / primary | #9a6a00 | #e0a800 |
| accent-subtle | rgba(154,106,0,.10) | rgba(224,168,0,.15) |
| danger | #9c2b1d | #ff6b6b |
| hover-1 | rgba(154,106,0,.10) | #333333 |
| ok | #2a9d6e | #4dd6a1 |

`primary` はlint用に `accent` と同値を持つ。製品の色名はaccentを使う。
背景・補助情報・通常操作は無彩色を基本とする。ホバーにはhover-1を使い、accent-subtleを流用しない。
アクセントは処理の途中、フォーカス、選んだ選択肢、オンの切り替え、進み具合の済んだ分に使う。
dangerは失敗に使う。okはこの窓だけが持つ副アクセントで、プログラムが応答している
（正常に動き続けている）ことだけに使い、操作や選択には使わない。正常な状態をaccentやdangerで示さない。
色の意味は文字・形・アクセシビリティ属性でも示す。通常文字は両テーマでWCAG AAの4.5:1以上を保つ。

テーマは自動・ライト・ダークを窓の中で選び、設定ファイルに保存して次の起動に残す。
自動ではOSの明暗に従い、変わればその場で切り替える。

## Typography

書体はOSのUIフォントとし、Windowsでは日本語を持つYu Gothic UIを使う。Webフォントを持ち込まない。
サイズ・太さ・行高はfrontmatterの4役割を使う。グループの見出しはtitle、本文と項目の名前はbody、
ボタン・選択肢・入力欄はlabel、補足・状態の文・失敗はbody-smとする。
項目の名前と状態名はbodyをsemiboldに、設定の項目名はbodyをmediumにして、階層を色と太さで示す。
独自のサイズを増やさない。

## Layout

- アプリ名は窓のタイトルバーが示す。窓の中にheaderを置かない。
- 窓の最上部に状態の帯を置き、本文がスクロールしても動かさない。帯はsurface-raisedの面に下辺1pxの枠を引き、
  左右16px・上下12pxの余白を取る。左に動かすプログラムごとのランプ、右に全体へ効く主な操作（すべてを起動する操作と
  ブラウザで開く操作）と設定を開く操作を並べ、狭い窓では次の行へ折り返す。ブラウザで開けるようになるまで、押せない理由・
  足りない物・次にすることをその下にmutedのbody-smの1文で書き、開けるようになったら消す。帯の操作も使えない間は場所を残す。
- ランプの行の下に、ランチャーとサーバーそれぞれのバージョンと、どちらに新しいバージョンがあるか・サーバーが未導入かを
  body-smの1文で、右に更新の操作を並べる。最新のバージョンを確かめられないことは、短い理由とともに同じ1文の末尾に書く。
  導入と更新は1つの操作で、新しい物だけを取る。更新の失敗はdanger、前の更新の結果はmutedの1文でその下に書き、帯の外に出さない。
  Releaseがまだ無いことは正常な状態として、失敗の色や文にしない。
- 本文は16pxの余白の1列とする。グループは見出し（title）・mutedのbody-smの短い説明・内容の順に縦に並べ、
  グループ同士を24px空ける。窓より高いときは本文が縦にスクロールし、本文のつまみは帯の下から始める。
- 最小の窓は360×300とし、この幅でも操作部品が左右16pxの余白の内に収まる。
- 余白は4/8/12/16/24pxを使う。ボタンの横14pxと、一覧の種類同士の20pxは部品固有の値とする。

## Elevation & Depth

階層は面の濃淡と1pxの境界で示し、影を使わない。重ねる面（モーダル・ドロップダウン）を作らない。
キーボードで移ったフォーカスは輪郭を描かずに枠の色をaccentにする。ポインタで押した物には付けない。

## Shapes

角丸は6pxとする。円はランプと切り替えの溝・つまみにだけ使い、円形のボタンを作らない。

## Components

- ランプは直径12pxの丸と「<名前> <状態名>」のbody-smの文字を並べる。応答している間はokで塗り、
  起動して応答を待つ間はaccentの輪、応答が無くなったらdangerの輪、自ら終了したらdangerで塗り、
  止まっている間はmutedの輪にする。色と塗りの組で状態を見分けられるようにし、色だけで伝えず、状態名を必ず書く。
- 動いている状態と、そこへ向かう途中の状態には別の状態名を付ける。途中は「〜しています」と書き、
  帯とグループで同じ状態を同じ名前で呼ぶ。
- 状態はsemiboldのbodyの短い状態名と、mutedのbody-smの補足を縦に並べて示す。
- 本文のつまみは右端に幅6px・6px角丸で、mutedを不透明度60%、ホバーとドラッグ中は100%で描く。
  ドラッグで動かせる。本文が窓に収まるときは出さない。
- 通常ボタンはsurface-raisedの面・1pxのborderの枠・6px角丸・上下8px左右14pxの余白とlabelの文字を使い、
  ホバーはhover-1とする。使えないボタンは場所を残して不透明度50%にし、フォーカスもクリックも受けない。
- 一つを選ぶ選択肢はボタンと同じ形で横に並べ、選んだ物をaccent-subtleの面とaccentの枠で示す。
  支援技術にはラジオボタンとして選択状態を渡す。
- Tab・Shift+Tabで操作部品を順に巡り、Enter・Spaceで押せる。
- グループの中の一覧は種類ごとにmutedのbody-smをsemiboldにした小見出しでまとめ、種類同士を20px、項目同士を12px空ける。
  項目は名前（semiboldのbody）と操作のボタンを1行に置き、狭い窓ではボタンを次の行へ折り返す。
  その下に状態名と補足をmutedのbody-smの1つの文として続け、進み具合の帯・失敗・確認の面をその項目の下に置く。
  使えない操作のボタンも場所を残す。
- 1行の入力欄はボタンと同じ面・枠・角丸・余白とlabelの文字を使い、フォーカス中は枠をaccentにする。
  空のあいだはmutedの文字で何を入れるかを示し、Enterで隣の実行ボタンと同じことをする。
  入力欄と、それを使うボタンを1行に並べ、狭い窓では折り返す。キーのような秘密の値の欄は
  1文字ごとに「•」を出して中身を伏せ、写しも切り取りもさせない。数の欄は同じ形で、幅を数字に合わせて96pxにする。
- パスのような長い値はsurface-raised・1px枠・6px角丸の面に全文を出し、折り返す。省略しない。
- 進み具合は高さ8px・6px角丸の帯で、地をborder、済んだ分をaccentで塗る。量と経過は帯の上の補足に文字でも書く。
- プログラムが書き出した行は、surface-raised・1px枠・6px角丸の面にmutedのbody-smで古い順に並べる。
  約8行（高さ184px）を超える分は面の中で縦にスクロールし、最下部にいる間は新しい行に追従し、窓の幅が変わって
  行が折り返し直しても最下部に留まる。上へ戻して読んでいる間は、新しい行が来ても見ている行を動かさない。
  面の上のホイールは、面が動ける間は面だけを動かし、端に着いてから本文を動かす。
  端末の制御文字は除く。行が無いあいだは面を置かない。
- 失敗はdangerのbody-smで、原因と対象のパスを書く。操作に結び付く失敗はそのグループの操作の下に、
  設定ファイルの失敗は本文の先頭に出す。一覧の項目の失敗は対象と原因を短く書いて、
  アドレスや値などの詳細はログに書き、ログを開くボタンを失敗の文のすぐ下に置く。
- 自動でやり直す処理は待つ間も状態の補足に、次に試すまでの秒と何回目かを書く。止める操作は待つ間も使える。
- フォルダの選択などはOSの標準のダイアログを使い、窓の中に作らない。
- 取り消せない操作のボタンを押すと、そのグループの操作の下に確認の面（surface-raised・1px枠・6px角丸・12pxの余白）を開く。
  消える物と残る物を名前とパスで並べ、実行とやめるの2つのボタンを置く。

### 設定

設定は帯の操作から開き、本文の場所に置き換えて出す。重ねる面にはせず、帯は残したまま、同じ操作で本文へ戻る。
開いている間、その操作は選んだ選択肢と同じくaccent-subtleの面とaccentの枠で示し、名前は変えない。
窓の使い方を変えるもの（インストール先・テーマ・サーバーの起動の仕方）を設定へ集め、本文には動かす操作だけを置く。
選んだ途端に効くもの（フォルダ・テーマ）はその場で保存する。検査が要るものは同じグループの保存ボタンでまとめて保存し、
元に戻すボタンを並べる。検査に通らない欄はその欄のすぐ下にdangerのbody-smで理由を書き、その欄を書き換えたら消す。
設定の各項目は名前（mediumのbody）と部品を1行に置き、狭い窓では部品を次の行へ折り返す。
オンとオフの切り替えは幅36px・高さ20pxの丸い溝と丸いつまみで描き、オンはaccentで塗ってつまみを右へ、
オフはmutedの縁でつまみを左へ置き、隣に状態名を書く。
保存した値と、動いているプログラムが使っている値が違う間は、設定とそのプログラムのグループに、
mutedの1文と再起動のボタンを出す。

## Verification

表示の規則は二層の試験で確かめる。

- GPUIの試験用の窓（`src/ui/tests.rs`）で、表示・操作・保存と、最小の窓で操作部品が余白の内に収まることを確かめる。
- 実際の文字組みとレンダラーによる描画は `cargo run --example screenshot -- DIR` の画像で、
  明暗・最小の窓・本文全体を見る。試験基盤の文字組みは実際の折り返しを再現しないため、
  長い文がはみ出す崩れはこの画像で見る。
