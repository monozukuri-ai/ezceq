# ezceq の使い方

BE-Bridge 7.0 の CEQ から、配管・ダクトの部材表と端ごとの接続を UTF-8 の JSON で取得できます。Python 3.10 以上と Rust を用意し、リポジトリ直下で実行します。

```sh
python -m pip install .
ezceq samples/synthetic/mixed-v7.ceq --encoding cp932
```

入力の文字コードには `cp932` または `utf-8` を指定します。同梱の自作図面には配管2件・ダクト2件があり、配管 `P00001` の端2がレジューサ `P00009` の端1につながっています。[自作図面の期待値](../samples/synthetic/mixed-v7.expected.json)

| JSON の項目 | 読み方 |
|---|---|
| `parts` | 入力順の部材表。`id` は種別とSEQ番号、`system` は系統名。配管の呼び径は `nominal_by_port`、ダクトの幅・高さ・径は `dimensions`、各端の座標と参照先は `ports` に入ります。 |
| `connections` | 両方の部材から互いを参照し、XYZが一致して相手端を一意に定められる接続。各端は部材IDと1始まりの端番号で表します。 |
| `unsupported_counts`、`diagnostics` | 未対応の部材や形状の件数と診断。部材の `line` を `doc.raw_record(line)` に渡すと元の38行をバイト列で取り出せます。 |

Pythonでは `ezceq.readfile(path, encoding="cp932")` でファイルを、`ezceq.read_ceq(data, encoding="cp932")` でバイト列を読みます。戻り値の `to_dict()` は辞書、`to_json()` はJSON文字列を返します。CLIの終了値は警告のみを含む正常終了が `0`、読み込み失敗が `1`、CEQのデータエラーを含む部分結果が `2` です。

## 同名DXFから部材を選択する

```sh
python -m pip install '.[dxf]'
ezceq samples/synthetic/mixed-v7.ceq --encoding cp932 --dxf
```

同じディレクトリの同名DXFを自動で探します。別のファイルを使う場合は `--dxf PATH` で指定します。`dxf.matched_parts` は一意に対応した部材数、`dxf.part_count` は読み取ったCEQの部材総数です。部材ごとの `placement_ids` から各配置を引けます。配置が複数ある場合、BLOCK定義のみの場合、DXFが見つからなかった場合も部材表に残ります。

モデル空間の子図形は `E49/E45` のように親のINSERT IDと子のIR IDを `/` でつなぎます。子図形を選択して `part_indices_for_entity` にこのパスを渡すと、対応するCEQ部材の添字を取得できます。[Pythonでの選択例](../README.md#select-a-component-in-a-dxf)
