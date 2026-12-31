use super::{ApiError, ApiResult, SideAnswer};
use regex::Regex;
use std::sync::LazyLock;

static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?xs)^
        (?:(?:请|麻烦)你?)?(?:帮我|替我)?\s*
        (?:
            (?:让|告诉|通知|转告|转达给?|转发给|转给|发送给|发给|交给)\s*(?:主|当前)任务
          | (?:跟|对|向|给)\s*(?:主|当前)任务\s*(?:说|转达|传达|(?:发送?|下达|下发)(?:一条|个)?(?:指令|消息|要求)?)
        )\s*[:：,，]?\s*(.*)$").unwrap()
});
static FORWARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?xs)^(?:(?:请|麻烦)你?)?(?:帮我|替我)?(?:把|将)\s*(.+?)\s*
        (?:告诉|转告|转达给?|转发给?|转给|传给|发送给|发给|同步给|交给|加入|加到)\s*(?:主|当前)任务[。！!]*$",
    )
    .unwrap()
});
static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x)^
        (?:这(?:个|条|段|些|份)|它|
        (?:你|刚才|刚刚|上面|上一条|上一个|上条|前面|上述|这(?:个|条|段|些|份)?|侧问)+
        (?:给出|提到|说)?的?(?:建议|回答|回复|方案|内容|结论|话))$
    ",
    )
    .unwrap()
});
static QUESTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[？?]|[吗呢么]$|会怎样|会怎么样|是否合适|有什么|怎么做|如何操作|^的|^要怎么")
        .unwrap()
});

pub(super) fn instruction(
    question: &str,
    reply_to: Option<&str>,
    last: Option<&SideAnswer>,
) -> ApiResult<Option<String>> {
    let Some(request) = REQUEST
        .captures(question)
        .or_else(|| FORWARD.captures(question))
    else {
        return Ok(None);
    };
    let text = request[1].trim().trim_end_matches([',', '，']).trim_end();
    let body = text.trim_end_matches(['。', '！', '!']).trim_end();
    if QUESTION.is_match(body) {
        return Ok(None);
    }
    if body.is_empty() || matches!(body, "指令" | "一条指令" | "消息") {
        return Err(ApiError::BadRequest("要给主任务转达什么？".into()));
    }
    if REFERENCE.is_match(body) {
        let answer = last
            .filter(|item| Some(item.id.as_str()) == reply_to && item.status == "completed")
            .and_then(|item| item.answer.as_deref())
            .filter(|answer| !answer.trim().is_empty())
            .ok_or_else(|| ApiError::Conflict("请写明要转达的内容。".into()))?;
        return Ok(Some(answer.to_owned()));
    }
    Ok(Some(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_explicit_requests_only() {
        for (question, text) in [
            ("让主任务补充风险分析", "补充风险分析"),
            ("请帮我告诉主任务：加上\n本周计划", "加上\n本周计划"),
            ("给主任务发一条指令：只列三点", "只列三点"),
            ("跟主任务说，改成表格", "改成表格"),
            ("把“原始数据附在最后”转告主任务", "“原始数据附在最后”"),
        ] {
            assert_eq!(
                instruction(question, None, None).unwrap().as_deref(),
                Some(text)
            );
        }
        for question in [
            "目前进展如何？",
            "主任务在做什么",
            "让主任务补充预算可以吗",
            "你让主任务做了哪些事",
            "给主任务发的指令有哪些",
            "请问如何让主任务补充风险分析",
            "如果让主任务先停下会怎样",
            "不要告诉主任务这些内容",
            "怎么给主任务发指令",
            "你觉得应该告诉主任务什么？",
            "举例说明「让主任务添加摘要」",
            "让主任务改成表格会怎么样",
        ] {
            assert_eq!(
                instruction(question, None, None).unwrap(),
                None,
                "{question}"
            );
        }
        assert!(instruction("转告主任务", None, None).is_err());
        assert!(instruction("把你刚才的建议告诉主任务", None, None).is_err());
    }
}
