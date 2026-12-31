---
name: wency-records
legacy: weekly
description: 将选定记录按日期整理为带来源的 Markdown 清单
metadata: {"operation":"dated_links","accept":".csv","output":"records.md","columns":["日期","标题","链接"],"sample":"日期,标题,链接\n2026-01-01,记录,https://example.org/1\n2026-01-01,记录,https://example.org/1","expected":"https://example.org/1"}
---

# 工作记录汇总

## 输入
选择一份 UTF-8 CSV，表头为 日期,标题,链接，日期格式为 YYYY-MM-DD，链接使用 HTTPS

## 步骤
读取选定周期的工作记录。按日期和原始顺序整理，以链接为依据去重，写出周期、总数和带来源的逐条摘要。

## 示例
清单含 3 条工作记录，每条附来源链接

## 核验
按链接去重，核对日期范围、记录数和每一条来源
