//! 小工具：常量时间比较与随机令牌。
//!
//! 存在的理由：令牌/签名比对用 `==` 会因为提前返回泄露"前几位对不对"，给远程
//! 计时攻击留出空间。这类比较散落在各处时很容易被写成 `==`，所以集中在这里，
//! 用的时候一眼能看出"这是安全比较"。

/// 常量时间比较两个字符串。
///
/// 长度不同会立刻返回 `false`——长度本身不是秘密（令牌长度是固定且公开的），
/// 真正的秘密在内容，所以长度判断不破坏常量时间语义。
pub fn constant_time_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.bytes()
        .zip(right.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_identical_strings() {
        assert!(constant_time_eq("token-abc", "token-abc"));
        assert!(!constant_time_eq("token-abc", "token-abd"));
        assert!(!constant_time_eq("token-abc", "token-ab"));
        assert!(!constant_time_eq("", "x"));
        assert!(constant_time_eq("", ""));
    }
}
