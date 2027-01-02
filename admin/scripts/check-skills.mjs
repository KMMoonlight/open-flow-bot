import assert from 'node:assert/strict';
import { createHash, randomUUID } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { join } from 'node:path';
import { fixture, button, capture, options, rounds, visible } from './upgrade-fixture.mjs';

const engine = { releaseAll() {}, async onRequest() { return false; } };
const path='/skill-library';
async function legacy(ctx,kind,bot=ctx.dev,account=ctx.alice) {
 const id=randomUUID(),created_at=new Date().toISOString(),save=kind==='csv';
 const name='wency-'+kind, title='历史技能 '+kind;
 const tools=['skill_view','read_file',...(save?['write_file']:[])];
 const description='核验我的文件',check='按原件核对',input='选择文件',example='核验结果';
 const content=`---
name: ${name}
description: ${description}
metadata:
  version: "1"
---
# ${title}

## 步骤
按用户指定的步骤处理。
${save?'按本次任务指定的文件名保存副本，附上核验结果。':'在对话中展示结果与核验依据。'}

## 核验
${check}。

## 所需工具
${tools.join(', ')}
`;
 const manifest={kind,name,title,tools,save,description,check,input,example,content,created_at,
   target:null,origin:'可信目录',digest:createHash('sha256').update(content).digest('hex')};
 const db=new DatabaseSync(join(ctx.root,'data/db/agent.db'));
 try {
   db.exec('BEGIN IMMEDIATE');
   db.prepare('INSERT INTO skill_installations(id,user_id,bot_id,changed_at) VALUES(?,?,?,?)').run(id,account.user_id,bot.id,created_at);
   const release = db.prepare('INSERT INTO skill_releases(skill_id,version,document) VALUES(?,?,?)');
   release.run(id,1,JSON.stringify({title,tools,digest:'v1'}));
   release.run(id,2,JSON.stringify(manifest));
   db.exec('COMMIT');
 } finally {db.close();}
 return (await ctx.request(path,undefined,account)).entries.find(e=>e.id===id);
}

async function verify(ctx, ui) {
 const { request, bob } = ctx;
 assert.deepEqual((await request(path)).entries, []);
 assert.ok(!(await request('/me')).capabilities.includes('skill_history'));
 for (const retired of ['/web-push', '/projects', '/reports', '/documents/read', '/documents/drafts', '/teams/example/boards', '/turns/example/workbench', '/file-checks', '/turns/example/browser', '/browser/environments', '/browser/logins']) {
   await request(retired, undefined, { status: 404 });
   await request(retired, {}, { status: 404 });
 }
 const csv=await legacy(ctx,'csv');
 assert.deepEqual(csv.versions.map(v => v.version), [2, 1]);
 assert.ok((await request('/me')).capabilities.includes('skill_history'));
 assert.deepEqual((await request(path, undefined, bob)).entries, []);
 await request(path, {kind:'csv'}, {status:405});
 await request(path+'/'+csv.id+'/run', {version:1}, {status:404});
 await ctx.restart();
 assert.deepEqual((await request(path)).entries, [csv]);
 console.log('PASS archived skills are private and read-only across restart, retired routes unavailable');
 if (!ui) return;
 const pc=await ctx.page('/skills?tab=templates',false,false,ctx.alice,{width:1366,height:768});
 const selected=pc.locator('a[href$="'+csv.id+'"]');
 await selected.waitFor();
 assert.equal(await pc.getByText('使用模板').count(),0);
 await capture(ctx,pc,'skills-library');
 await selected.click();
 const versions = pc.getByRole('combobox',{name:'查看版本'});
 await versions.selectOption('1');
 await visible(pc,'此版本未保存技能原文');
 assert.equal(await button(pc,'复制为个人技能').count(),0);
 await versions.selectOption('2');
 await button(pc,'复制为个人技能').waitFor();
 for (const action of ['试跑', '启用', '发布', '更新']) assert.equal(await button(pc,action).count(),0);
 await capture(ctx,pc,'skills-version');
 await button(pc,'复制为个人技能').click();
 const copy=pc.getByRole('dialog',{name:'新建技能'});
 assert.equal(await copy.getByPlaceholder('research-digest').inputValue(),'wency-csv');
 const text=copy.locator('textarea');
 assert.match(await text.inputValue(),/按用户指定的步骤处理/);
 await text.fill((await text.inputValue())+'\n按项目分组。');
 await button(copy,'创建技能').click();
 await copy.waitFor({state:'hidden'});
 const savedSkill=await ctx.request('/skills/wency-csv');
 assert.match(savedSkill.content,/按项目分组/);
 assert.doesNotMatch(savedSkill.content,/metadata:|^---/);
 await pc.getByRole('row').getByText('wency-csv',{exact:true}).waitFor();
 await pc.getByRole('navigation',{name:'技能管理'}).getByRole('link',{name:'技能版本',exact:true}).click();
 await selected.click();
 await button(pc,'复制为个人技能').click();
 await button(copy,'创建技能').click();
 await visible(copy,'该名称已有技能，请换个名称');
 assert.equal((await ctx.request('/skills/wency-csv')).content,savedSkill.content);
 await button(copy,'取消').click();
 await pc.reload();
 await button(pc,'复制为个人技能').waitFor();
 assert.deepEqual((await request(path)).entries, [csv]);
 assert.equal((await request('/skills/wency-csv')).content,savedSkill.content);
 await pc.close();
 console.log('PASS personal copy, duplicate-name recovery, reload and original version unchanged');
}

for (let i=0;i<rounds;i++) await fixture(ctx=>verify(ctx,!options['api-only'] && i===0),true,engine);
