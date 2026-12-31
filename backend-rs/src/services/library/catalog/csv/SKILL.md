---
name: wency-csv
description: 合并多份表头一致的表格，按完整行去重，保留首次出现的顺序
metadata: {"operation":"merge_rows","accept":".csv","output":"merged.csv"}
---

# 合并 CSV

## 输入
选择 2 至 8 份 UTF-8 CSV，第一行为相同表头，每份至多 5000 条记录

## 步骤
按选择顺序解析 CSV 引号和换行。核对字段名和顺序。将公式文本按普通文本保存，按全部字段去重。输出一份带单个表头的 UTF-8 CSV。

## 示例
两份各 3 条、重合 1 条的表格合并为 merged.csv，共 5 条记录

## 核验
核对表头、完整行内容、去重后行数和首次出现顺序
