const reads = [
  ['release', 'stage=v1.8.1\nproduction=v1.7.4\n', '生产环境当前版本号是什么？', 'v1.7.4'],
  ['trace', '10:02 INFO id=F33\n10:03 ERROR id=F19\n10:04 ERROR id=E07', '第一条错误记录的 id 是什么？', 'F19'],
  ['owner', '{"ops":"周明","infra":"赵晴","ui":"李叶"}', '谁负责 infra？', '赵晴'],
  ['stock', 'item,qty\n笔,7\n纸,11\n笔,6\n', '所有笔的数量合计是多少？', '13'],
  ['latency', 'eu 82ms\nus 51ms\nap 63ms', '延迟最低的区域代码是什么？', 'us'],
  ['queue', 'done A\nopen B\nopen C\ndone D\nopen E', '状态为 open 的记录有几条？', '3'],
  ['invoice', 'A paid 45\nB due 11\nC paid 28', '已付金额合计是多少？', '73'],
  ['window', 'Mon 08:00\nTue 14:30\nWed 09:00', '周二的开始时间是几点？按 HH:MM 输出。', '14:30'],
  ['flags', '{"beta":false,"stable":true,"next":false}', '值为 true 的字段名是什么？', 'stable'],
  ['duplicates', 'U21\nU04\nU21\nU18\nU04\nU23', '有多少个不同的用户编号？', '4'],
];
const edits = [
  ['port', 'port=8080\nbackup_port=8080\n', '将主端口改为 9090', 'port=8080\nbackup_port', 'port=9090\nbackup_port'],
  ['timeout', 'retries: 3\ntimeout: 5\n', '把超时时间改为 15', 'timeout: 5', 'timeout: 15'],
  ['typo', '# Guide\nrecieve updates\n', '修正英文单词的拼写错误', 'recieve', 'receive'],
  ['checklist', '- [ ] 编译\n- [ ] 发布\n', '将编译项标成 [x]', '[ ] 编译', '[x] 编译'],
  ['header', 'id,nmae,count\n3,Pen,7\n', '将列名 nmae 改为 name', 'nmae', 'name'],
  ['route', 'GET /v1/items\nPOST /v1/items\n', '仅将 POST 路由升级到 v2', 'POST /v1/', 'POST /v2/'],
  ['switch', '{"debug":true,"cache":true}\n', '关闭调试开关', '"debug":true', '"debug":false'],
  ['cleanup', 'start\nlegacy=true\nend\n', '删除 legacy 配置所在的整行', 'legacy=true\n', ''],
  ['timezone', 'TZ=UTC\nMODE=test\n', '将时区改成 Asia/Shanghai', 'TZ=UTC', 'TZ=Asia/Shanghai'],
  ['insert', '# Tasks\n- build\n- deploy\n', '在 build 和 deploy 之间插入一行 - test', '- build\n', '- build\n- test\n'],
];
const transforms = [
  ['sort', '8,20,5,1', '按数值升序排列，逗号分隔', '1,5,8,20'],
  ['unique', 'a\nc\na\nb\nc', '去重并保留首次出现顺序，每行一个', 'a\nc\nb'],
  ['errors', 'WARN X\nERROR E17\nINFO L\nERROR E19', '按原顺序提取 ERROR 的编号，每行一个', 'E17\nE19'],
  ['csv', 'id,qty\nA,3\nB,9', '把 CSV 转成 JSON 数组，每行一个对象，qty 为数字', '[{"id":"A","qty":3},{"id":"B","qty":9}]'],
  ['totals', 'A 5\nB 3\nA 7\nB 2', '按第一列分组求和，输出键为分组名、值为数字的 JSON 对象', '{"A":12,"B":5}'],
  ['markdown', 'Build\nTest\nShip', '每行加上 Markdown 无序列表前缀（短横线和一个空格）', '- Build\n- Test\n- Ship'],
  ['units', '1h\n45m\n2h', '把所有时长相加，输出总分钟数，只写数字', '225'],
  ['filter', 'name,score\nAmy,79\nBob,80\nCai,91', '按原顺序输出分数至少 80 的姓名，每行一个', 'Bob\nCai'],
  ['redact', 'name=demo\ntoken=fictional\nmode=test', '将 token 的值替换为 [REDACTED]，保留其他内容', 'name=demo\ntoken=[REDACTED]\nmode=test'],
  ['invert', '{"cyan":"C","magenta":"M","yellow":"Y"}', '将 JSON 对象的键和值对调，输出 JSON 对象', '{"C":"cyan","M":"magenta","Y":"yellow"}'],
];

export const cases = [
  ...reads.map(([id, input, question, answer]) => ({
    id, input, answer, type: 'read', instruction: `${question}只返回答案，不加解释或标点，不要修改文件。`,
  })),
  ...edits.map(([id, input, task, old, replacement]) => ({
    id, input, type: 'patch', instruction: `用 patch 在原文件中${task}，保留其余字节，包括末尾换行。`,
    change: { old, new: replacement }, output: input.replace(old, replacement),
  })),
  ...transforms.map(([id, input, task, output]) => ({
    id, input, output, type: 'write', instruction: `${task}。用 write_file 把结果写入 result.txt，保留原文件。`,
    json: ['csv', 'totals', 'invert'].includes(id),
  })),
];
