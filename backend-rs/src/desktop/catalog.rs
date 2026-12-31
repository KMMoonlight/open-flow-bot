use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::io::{BufRead, Write};

fn spec(id: &str) -> Result<Value> {
    let (name, description, properties, required) = match id {
        "time" => (
            "world_time",
            "查询 IANA 时区的当前时间，或将指定 RFC3339 时间转换到该时区",
            json!({
                "timezone":{"type":"string","description":"例如 Asia/Shanghai"},
                "instant":{"type":"string","description":"可选，例如 2025-01-01T00:00:00Z"}
            }),
            vec!["timezone"],
        ),
        "csv" => (
            "csv_summary",
            "按列名统计带表头的 CSV 文本中的数值，返回行数、合计、最小值、最大值与平均值",
            json!({
                "csv":{"type":"string","description":"包含表头的 CSV 文本"},
                "column":{"type":"string","description":"数值列名"}
            }),
            vec!["csv", "column"],
        ),
        _ => bail!("未知本机 MCP 服务"),
    };
    Ok(
        json!({"name":name,"description":description,"inputSchema":{"type":"object",
        "properties":properties,"required":required,"additionalProperties":false}}),
    )
}

fn call(id: &str, args: &Value) -> Result<String> {
    if id == "time" {
        let zone = args["timezone"]
            .as_str()
            .context("请提供时区")?
            .parse::<chrono_tz::Tz>()?;
        let time = match args["instant"].as_str() {
            Some(s) => chrono::DateTime::parse_from_rfc3339(s)?.with_timezone(&zone),
            None => chrono::Utc::now().with_timezone(&zone),
        };
        return Ok(format!("{zone} {}", time.to_rfc3339()));
    }
    let raw = args["csv"].as_str().context("请提供 CSV 文本")?;
    let column = args["column"].as_str().context("请提供列名")?;
    let mut reader = csv::Reader::from_reader(raw.as_bytes());
    let mut headers = reader
        .headers()?
        .iter()
        .enumerate()
        .filter(|(_, s)| s.trim() == column);
    let (pos, _) = headers.next().context("未找到指定列")?;
    ensure!(headers.next().is_none(), "列名重复");
    let (mut count, mut sum, mut min, mut max) = (0usize, 0.0, f64::INFINITY, f64::NEG_INFINITY);
    for row in reader.records() {
        let value = row?[pos].trim().parse::<f64>().context("该列含非数值项")?;
        sum += value;
        ensure!(sum.is_finite(), "数值超出范围");
        min = min.min(value);
        max = max.max(value);
        count += 1;
    }
    ensure!(count > 0, "该列没有数据");
    Ok(json!({"count":count,"sum":sum,"min":min,"max":max,"mean":sum/count as f64}).to_string())
}

pub fn serve(service: &str) -> Result<()> {
    let tool = spec(service)?;
    let mut output = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let Some(id) = request.get("id") else {
            continue;
        };
        let result = match request["method"].as_str() {
            Some("initialize") => {
                json!({"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":service,"version":env!("CARGO_PKG_VERSION")}})
            }
            Some("tools/list") => json!({"tools":[tool]}),
            Some("tools/call") if request["params"]["name"] == tool["name"] => {
                let reply = call(service, &request["params"]["arguments"]);
                json!({"isError":reply.is_err(),"content":[{"type":"text","text":reply.unwrap_or_else(|e|e.to_string())}]})
            }
            _ => {
                writeln!(
                    output,
                    "{}",
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
                )?;
                output.flush()?;
                continue;
            }
        };
        writeln!(
            output,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"result":result})
        )?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_catalog() -> Result<()> {
        assert!(spec("unknown").is_err());
        assert!(
            call(
                "time",
                &json!({"timezone":"Asia/Shanghai","instant":"2025-01-01T00:00:00Z"})
            )?
            .ends_with("08:00:00+08:00")
        );
        assert!(call("time", &json!({"timezone":"unknown"})).is_err());
        assert!(call("csv", &json!({"csv":"a,a\n1,2","column":"a"})).is_err());
        assert!(call("csv", &json!({"csv":"a\nNaN","column":"a"})).is_err());
        let stats: Value = serde_json::from_str(&call(
            "csv",
            &json!({"csv":"a,b\n1,12\n2,16","column":"b"}),
        )?)?;
        assert_eq!(stats["sum"], 28.0);
        Ok(())
    }
}
