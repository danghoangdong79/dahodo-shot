# How accurate is the masking?

Short answer: good, not perfect. Always look at the image before you send it.

All samples are made up. Results are from v0.8.14 on Windows 11. Your screens will differ.

| Test | What it checks | Result |
|---|---|---|
| [`redact_bench.py`](../tests/redact_bench.py) | 7 kinds of secret, 4 fonts, 4 sizes, light and dark | Masked 216 of 224 |
| Same, harmless lines | Dates, versions, log lines | Masked 1 of 256 by mistake |
| Same, Vietnamese | Phone numbers and IP addresses | Missed 4 of 352 |
| Same, Vietnamese harmless lines | Amounts and dates | Masked 4 of 384 by mistake |
| [`size_bench.py`](../tests/size_bench.py) | Sizes and material codes, as in a bill of quantities | Masked 13 of 960 by mistake |
| [`column_bench.py`](../tests/column_bench.py) | One click on a price in a table | 156 clicks hid all 1,092 figures |
| [`contract_bench.py`](../tests/contract_bench.py) | One click on an amount in a contract page, half of them blurred and tilted like a scan | 144 clicks hid every amount |

## Known gaps

- All 8 missed secrets were AWS secret keys set in bold Courier.
- A price mask sometimes covers the word next to the amount. That happened 33 times in the contract test.
- An amount repeated elsewhere on the page needs its own click.
- `Shift+X` does not hide prices. It tells you when it notices some.

## Run it yourself

```powershell
pip install pillow
cargo build --release -p shot-win
python tests/redact_bench.py target/release/dahodo-shot.exe
```

The other tests take the same argument. If something slips through on your screen, please [open an issue](https://github.com/danghoangdong79/dahodo-shot/issues) with a made-up sample.
