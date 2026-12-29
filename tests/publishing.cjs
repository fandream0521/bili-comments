// Run both phases with an in-memory fake transport only.
const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {runInNewContext} = require("node:vm");
const script = name => readFileSync(__dirname+"/../backend/src/reply/"+name+".js","utf8");
const root = {type:1,oid:3,rpid:10,mid:21,root:0,parent:0,content:{message:"原评"}};
const child = {...root,rpid:11,mid:22,root:10,parent:10,content:{message:"回复"}};
const target = {bv:"BV0000000001",id:"10",root:"10",parent:"",author:"21",owner:"23",
  text:"原评",rootText:"原评",rootAuthor:"21",body:"测试 &+? /*submit*/null\n第二行"};
async function fake(options={}) {
  const {publish=true,me=23,code=0,owner=23,overrides={},replies=[child],expected=0}=options;
  const t={...target,...overrides};
  const js=script("inspect").replace("/*submit*/null",()=>publish?script("submit"):"null")
    .replace("/*target*/null",()=>JSON.stringify(t));
  let writes=0,valid=false;
  const ctx={location:{href:"https://api.bilibili.com/x/web-interface/nav"},
    window:{cookieStore:{get:async()=>options.expired?null:{value:"fixture"}}},
    URLSearchParams,AbortSignal,setTimeout,
    fetch:async (path,opts)=>{
      let data;
      if (path.startsWith("/x/web-interface/view?")) data={aid:3,bvid:t.bv};
      else if (path.startsWith("/x/v2/reply/reply?")) {
        data={root,replies};
        if (writes && options.listed) {
          data.page={count:21,size:20};
          if(path.includes("pn=2&")) data.replies=[{...child,mid:23,rpid:101,parent:Number(t.id),content:{message:t.body}}];
        }
      }
      else if (path==="/x/web-interface/nav") data={mid:me,isLogin:true};
      else {
        ++writes;
        valid=opts.method==="POST" && path==="/x/v2/reply/add" && opts.redirect==="error" &&
          opts.mode==="same-origin" && opts.body.get("root")==="10" &&
          opts.body.get("parent")===t.id && opts.body.get("message")===t.body;
        if(options.timeout)throw Error("timeout");
        if(options.denied)return {ok:false,status:412};
        data={rpid:101,reply:{...child,rpid:101,parent:Number(t.id),mid:owner,content:{message:t.body}}};
        if(options.empty)data={};
      }
      return {ok:true,json:async()=>({code:opts.method==="POST"?code:0,data,message:options.message})};
    }};
  runInNewContext(js,ctx);
  await new Promise(resolve=>setImmediate(resolve));
  runInNewContext(js,ctx);
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(writes,expected);
  if(expected)assert.equal(valid,true);
  if(options.message)assert.equal(ctx.window.__replyResult.hint,options.hint);
  if(options.listed)assert.equal(ctx.window.__replyResult.listed,true);
  return ctx.window.__replyResult?.state;
}
(async()=>{
  assert.equal(await fake({publish:false}),"ready");
  assert.equal(await fake({overrides:{text:"其他"}}),"unavailable");
  assert.equal(await fake({overrides:{author:"24"}}),"unavailable");
  assert.equal(await fake({me:99}),"identity");
  assert.equal(await fake({expired:true}),"identity");
  assert.equal(await fake({replies:[{...child,mid:23}]}),"duplicate");
  assert.equal(await fake({expected:1}),"accepted");
  assert.equal(await fake({expected:1,listed:true}),"accepted");
  assert.equal(await fake({expected:1,overrides:{id:"11",text:"回复",author:"22",parent:"10"}}),"accepted");
  assert.equal(await fake({expected:1,code:-1}),"rejected");
  assert.equal(await fake({expected:1,code:12074,message:"模拟说明",hint:"模拟说明"}),"rejected");
  assert.equal(await fake({expected:1,code:12074,message:"https://example.org/?x=1",hint:""}),"rejected");
  assert.equal(await fake({expected:1,denied:true}),"restricted");
  for(const options of [{timeout:true},{owner:22},{empty:true}])
    assert.equal(await fake({...options,expected:1}),"unknown");
  console.log("通过：只读核验、主楼与子回复、账号变更、重复目标、单次提交、限制和回执异常");
})().catch(e=>{console.error(e);process.exitCode=1;});
