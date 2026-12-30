# LeanRows Microsoft Store listing

Paste each field into Partner Center > your app > Submission > Store listings > English (United States). Every value below was checked against the README and the app on 2026-10-24. The version, file types, description, features and "What's new" were updated for 0.3.0 on 2026-10-30 from the README and the 0.3.0 release notes. The version and "What's new" were updated for 0.4.0 on 2026-11-02 and for 0.5.0 on 2026-11-06, and for 0.5.1 on 2026-11-07. For 0.6.0 on 2026-11-14 the version, description, features and "What's new" were updated; the description is the AlternativeTo full description with the hide-columns line. For 0.6.1 on 2026-11-15 the version and "What's new" were updated; the package now shows the reserved name LeanRows CSV Viewer. For 0.7.0 on 2026-11-25 the version, description, features and "What's new" were updated, and "What's new" is given for the Japanese, Simplified Chinese and Traditional Chinese listings too. For 0.8.0 on 2026-12-01 the version and "What's new" were updated.

## Product

- Product name (reserve this exact name): LeanRows CSV Viewer (reserved 2026-11; the MSIX manifest DisplayName is set to it, and the package identity, executable and window title stay LeanRows)
- Publisher display name: Lean Apps Studio
- Short title (50 characters or fewer): LeanRows: large CSV viewer
- Version in this pack: 0.8.0 (package version 0.8.0.0)
- File types it opens: CSV, TSV, JSON Lines, NDJSON, and log files (.csv, .tsv, .jsonl, .ndjson, .log). Excel workbooks (.xlsx) open from inside the app; the package does not register .xlsx.

## Short description

Open very large CSV, TSV, JSON Lines, and log files without loading them into memory.

(85 characters.)

## Description

Open CSV files too big for Excel. Excel stops at 1,048,576 rows. LeanRows opens CSV, TSV, JSONL, NDJSON, log and text files of any size on Windows, plus Excel .xlsx workbooks one sheet at a time.

It never loads the whole file. A 1.5 GB CSV with 20 million rows was read to the end at a peak of 18.4 MB of memory, so it stays usable on a work laptop that is short on RAM.

Click a column header to sort the whole file, as text or as numbers.
Hide columns you do not need, per tab, without changing the file.
Search the whole file, jump to any row, and open several files as tabs.
A single program of about 1.3 MB. No installer, no admin rights, no runtime. Read-only, so your file is never changed.
No telemetry and no network access: the Store keeps LeanRows up to date, so this edition has no update check of its own.
Five themes, including two softer dark themes.
The interface is in English, Simplified Chinese or Japanese.

Free and MIT licensed. Install from the Microsoft Store, winget, Scoop or Chocolatey, or download the portable ZIP from GitHub.

## Product features

- Opens CSV and TSV files with millions of rows
- Memory use stays small because only visible rows are kept
- First rows appear while the rest of the file is still being indexed
- Quote-aware CSV and TSV, including line breaks inside quoted fields
- JSON Lines, NDJSON, log, and text files shown one line per row
- Excel .xlsx workbooks: the stored values, one worksheet at a time
- Find text, forward and backward, with an optional case-insensitive mode
- Opens a file again at the row and column where you stopped
- Go to any row number
- Copy selected rows as tab-separated text
- Hide columns you do not need, per tab, without changing the file
- Each file opens in its own tab in one window
- Strictly read-only: the source file is never changed
- Light, dark, and system themes; high contrast supported
- Interface in English, Simplified Chinese and Japanese
- No network access and no telemetry
- Free and open source (MIT License)

## Search terms (7)

- csv viewer
- large csv
- tsv
- jsonl
- log viewer
- big data file
- read only

## Category

- Category: Productivity
- Subcategory or secondary category: Utilities & tools

## What's new in this version

Paste each paragraph into the listing of its language.

English (United States):

Files separated by semicolons, tabs or pipes now open in columns. LeanRows looks at the start of a .csv file to choose its separator, and More > Separator lets you choose another for the open file. Text files in the Western European encoding code page 1252 now show their accented letters, and More > Encoding lets you choose how the open file is read. Sheets in .xlsx workbooks can now be sorted like CSV files, in text or numeric order; dates and times sort in time order. A byte order mark at the start of a file no longer appears in the first cell. Settings now show which version of LeanRows is running. Your files are never changed.

Japanese (ja-JP):

セミコロン、タブ、縦棒で区切られたファイルも列に分けて表示するようになりました。.csv ファイルの先頭を見て区切り文字を選び、[その他] > [区切り文字] で開いているファイルの区切り文字を変更できます。西ヨーロッパ言語の文字コード (コード ページ 1252) のテキスト ファイルで、アクセント付きの文字が正しく表示されるようになり、[その他] > [文字コード] で読み方を選べます。.xlsx ブックのシートも CSV ファイルと同じように、文字列順または数値順に並べ替えられます。日付と時刻は時間の順に並びます。ファイル先頭のバイト オーダー マークが最初のセルに表示されなくなりました。「設定」に、実行中の LeanRows のバージョンが表示されるようになりました。ファイル自体は変更されません。

Chinese (Simplified, zh-Hans):

以分号、制表符或竖线分隔的文件现在也会按列显示。LeanRows 会查看 .csv 文件的开头来选择分隔符，也可以在“更多 > 分隔符”中为打开的文件选择其他分隔符。使用西欧编码（代码页 1252）的文本文件现在可以正确显示带重音的字母，可在“更多 > 编码”中选择读取打开的文件时使用的编码。现在可以像 CSV 文件一样对 .xlsx 工作簿中的工作表排序，按文本或按数字均可；日期和时间按时间先后排列。文件开头的字节顺序标记不再出现在第一个单元格中。“设置”中现在会显示正在运行的 LeanRows 版本。文件本身不会被修改。

Chinese (Traditional, zh-Hant):

以分號、定位字元或直線分隔的檔案現在也會依欄顯示。LeanRows 會查看 .csv 檔案的開頭來選擇分隔符號。介面為英文，可在 More > Separator 中為開啟的檔案選擇其他分隔符號。使用西歐編碼（字碼頁 1252）的文字檔案現在可以正確顯示帶重音的字母，可在 More > Encoding 中選擇讀取開啟的檔案時使用的編碼。現在可以像 CSV 檔案一樣對 .xlsx 活頁簿中的工作表排序，依文字或依數字均可；日期和時間會依時間先後排列。檔案開頭的位元組順序標記不再出現在第一個儲存格中。「設定」中現在會顯示正在執行的 LeanRows 版本。檔案本身不會被修改。

The three translations come from #63, #64, #65 and #66, shortened. They were checked by back translation, not by a native speaker.

## Copyright and trademark info

Copyright (c) 2026 Abdulfatah Bahbouh. Released under the MIT License.

## Links

- Website: https://abooodbah.github.io/leanrows/
- Support contact: https://github.com/abooodbah/leanrows/issues
- Privacy policy: https://github.com/abooodbah/leanrows#privacy-policy

## Additional information

- Pricing: Free. No in-app purchases, no ads, no subscriptions.
- Personal information: the app does not access, collect, or transmit personal information.
- System requirements: Windows 10 version 1809 or later, or Windows 11, x64. No other runtime is needed.

## Screenshots

Upload the files in `store/screenshots/` in this order (Desktop, 1920x1080). Each one is the packaged app running on Windows 11 with public sample files from this repository or generated sample data.

| File | Caption |
| --- | --- |
| 01-weather-csv.png | A CSV file of weather station readings. |
| 02-two-million-rows.png | A 147 MB CSV with 2,000,001 rows, fully indexed. |
| 03-tabs-log.png | A CSV, a JSON Lines file, and a log file open as tabs. |
| 04-jsonl-light.png | A JSON Lines file in the light theme. |
