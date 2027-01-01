type Member = { id: string; name: string };

const intent = /讨论|探讨|分工|协作|商量|请教|沟通|联系|发消息|问问|问一下|帮我问|转告|发给|分头|商讨|合作|协商|一起|复核|负责|聊聊|聊一下|交流|征求|对接|核对|(?:请|让|找|叫).{0,64}(?:帮忙|做|写|看|分析|检查|评估|研究|确认)|\b(?:discuss|collaborate|ask|work with|delegate|consult|message)\b/i;
const negative = /不要|无需|不用|不需要|别(?:再|和|跟|找|让|联系|发|问)|取消协作|do not|don't|don’t|翻译这句话|举个例子/i;
const before = /(?:和|跟|与|找|让|叫|请教|向|问|问一下|给|联系|转告|邀请|、|,|，|@|\b(?:with|and|ask|consult|message|to))\s*$/;
const after = /^\s*(?:bot(?:[^a-z0-9_]|$)|助手|讨论|探讨|一起|负责|分工|复核|协作|商量|帮忙|聊聊|看看|分析|检查)/;

function mentions(text: string, name: string, names: string[]) {
  if (!name) return false;
  for (let at = text.indexOf(name); at >= 0; at = text.indexOf(name, at + name.length)) {
    const left = text.slice(0, at);
    const right = text.slice(at + name.length);
    const overlaps = names.some(other => {
      if (other.length <= name.length) return false;
      for (let pos = other.indexOf(name); pos >= 0; pos = other.indexOf(name, pos + name.length)) {
        if (at >= pos && text.startsWith(other, at - pos)) return true;
      }
      return false;
    });
    if ((/^\w/.test(name) && /\w$/.test(left)) ||
        (/\w$/.test(name) && /^\w/.test(right.replace(/^bot/, ""))) || overlaps) continue;
    if (before.test(left) || after.test(right)) return true;
  }
  return false;
}

export function namedDiscussion(value: string, peers: Member[], lead?: Member) {
  const text = value.trim().toLowerCase();
  if (/^[/>`]/.test(text) || !intent.test(text) || negative.test(text)) return [];
  const names = peers.map(peer => peer.name.trim().toLowerCase());
  const primary = lead?.name.trim().toLowerCase();
  if (primary) names.push(primary);
  const named = peers.filter((_, i) => mentions(text, names[i], names));
  if (named.length > 4 || named.some(m => m.name.trim().toLowerCase() === primary) || new Set(named.map(m => m.name.trim().toLowerCase())).size !== named.length) return [];
  return named;
}
