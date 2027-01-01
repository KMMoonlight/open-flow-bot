'use strict';
const dns=require('node:dns').promises;
dns.lookup=async name=>{
  if (!['example.com','example.org'].includes(name)) throw Error('fixture host only');
  return [{address:'93.184.216.34',family:4}];
};
const {chromium}=require('playwright');
const launch=chromium.launch.bind(chromium);
const login='<!doctype html><meta charset="utf-8"><style>body{margin:16px;font:16px sans-serif}'+
  'label{display:block;height:24px}input,button{box-sizing:border-box;height:42px;width:280px;display:block;margin:0 0 8px;font:16px sans-serif}</style>'+
  '<h2 style="margin:0 0 8px;height:36px">Example account</h2><label for="pw">Password</label><input type="password" id="pw">'+
  '<label for="code">Verification code</label><input autocomplete="section-signin one-time-code" id="code"><button id="submit">Sign in</button>'+
  '<button id="move">Other site</button><script>document.querySelector("#submit").onclick=()=>{console.log(document.querySelector("#code").value); if(document.querySelector("#pw").value && document.querySelector("#code").value) location.href="/done"};'+
  'document.querySelector("#move").onclick=()=>location.href="https://example.org/change";</script>';
chromium.launch=async options=>{
  const browser=await launch({...options,channel:undefined,chromiumSandbox:false,executablePath:process.env.TEST_CHROMIUM_BINARY});
  const create=browser.newContext.bind(browser);
  browser.newContext=async settings=>{
    const context=await create(settings);
    const newPage=context.newPage.bind(context);
    context.newPage=async()=>{
      const page=await newPage();
      await page.route('**/*',async route=>{
        const url=new URL(route.request().url());
        if (url.pathname==='/effects') return route.fulfill({
          contentType:'text/html; charset=utf-8',
          body:'<form action="/effects"><input name="q" type="search"><button>搜索</button></form>'+
            '<a href="/effects#guide" id="guide">指南</a><a href="/report.txt" id="report">下载</a>'+
            '<a href="https://example.org/report.txt" id="external" download>其他站点</a>',
        });
        if (url.pathname==='/report.txt') return route.fulfill({
          headers:{'content-type':'application/octet-stream','content-disposition':'attachment; filename="report.txt"'},
          body:'local report',
        });
        const signed=(await context.cookies(url.origin)).some(c=>c.name==='session');
        const isDone=url.pathname==='/done';
        return route.fulfill({
          headers:{'content-type':'text/html; charset=utf-8',...(isDone?{'set-cookie':'session=mock-authenticated; HttpOnly; Secure; Path=/; SameSite=Strict'}:{})},
          body:signed||isDone?'<h2>Ready for work</h2><button>Open project</button>':login,
        });
      });
      return page;
    };
    return context;
  };
  return browser;
};
require('./server.js');
