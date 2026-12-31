import { describe, expect, it } from "vitest";
import type { Message } from "@/types";
import type { ExecutionDetail } from "@/api-types/ExecutionDetail";
import { taskProgress } from "./taskProgress";
import { toolHistory } from "./toolHistory";

const running = {id:"t", status:"running", can_resume:false, pause_requested:false};
const data = (action:string,tool:string|null=null) => ({
  summary:{id:"t",status:"running",action,tool},participants:[],steps:[],
}) as unknown as ExecutionDetail;
const show = (info?:ExecutionDetail, messages:Message[]=[],turn=running) =>
  taskProgress(turn,messages,toolHistory(messages),info);

describe("in-chat progress",()=>{
  it("uses a real text delta rather than an empty draft as the streaming signal",()=>{
    const first = {turn_id:"t", role:"assistant", is_draft:true, draft_content:""} as Message;
    expect(show(undefined,[first])).toMatchObject({streaming:false,current:"等待服务响应"});
    expect(show(undefined,[{...first,draft_content:"这是正文"}])).toMatchObject({streaming:true});
    expect(show(undefined,[{...first,turn_id:"another",draft_content:"旧内容"}]).streaming).toBe(false);
  });
  it("distinguishes a delegated step from a service wait and hides unknown tool names",()=>{
    const info=data("tool_started","subagent");
    info.participants.push({turn_id:"child",bot:"研究助手",status:"running"});
    expect(show(info).current).toBe("等待研究助手返回结果");
    expect(show(data("tool_started","private_name")).current).toBe("正在处理请求");
    expect(show({...info,summary:{...info.summary,action:"model",tool:null}}).current).toBe("等待服务响应");
  });
  it("counts only confirmed successes and keeps terminal and pause signals authoritative",()=>{
    const info=data("tool_started","write_file");
    for (const [tool,result] of [["read_file","ok"],["write_file","denied"]])
      info.steps.push({kind:"tool.finished",tool,result,created_at:"",duration_ms:2});
    expect(show(info).completed).toBe("读取文件");
    expect(show(info,[],{...running,pause_requested:true}).current).toMatch(/收尾/);
    expect(show(info,[],{...running,status:"paused",can_resume:true}).current).toMatch(/进度已保存/);
    expect(show(info,[],{...running,status:"cancelled"}).current).toBe("已停止生成");
    expect(show(info,[],{...running,status:"interrupted"}).current).toBe("回复已中断");
  });
  it("keeps an unknown write receipt separate from a safe read",()=>{
    const write={turn_id:"t",role:"assistant",tool_calls:[{id:"x",name:"write_file"}]} as Message;
    const receipt={turn_id:"t",role:"tool",tool_call_id:"x"} as Message;
    expect(show(undefined,[write])).toMatchObject({effects:true,uncertain:true});
    expect(show(undefined,[write,receipt])).toMatchObject({effects:true,uncertain:false});
    expect(show(undefined,[{...write,tool_calls:[{id:"x",name:"read_file"}]}]).risk).toBe(false);
  });
  it("identifies a single uncertain file by basename, leaving arguments and command details private",()=>{
    const unknown=(name:string,args:unknown)=>show(undefined,[{
      turn_id:"t",role:"assistant",tool_calls:[{id:"x",function:{name,arguments:args}}],
    } as Message],{...running,status:"interrupted"}).receipt;
    const data={path:"project/核对记录.txt",content:"PRIVATE"};
    expect(unknown("write_file",JSON.stringify(data))).toBe("核对记录.txt · 操作回执待核对");
    expect(unknown("shell",data)).toBe("操作回执待核对");
    expect(unknown("write_file","bad")).toBe("操作回执待核对");
  });
});
