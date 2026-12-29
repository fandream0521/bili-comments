const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { runInNewContext } = require("node:vm");
const bv = "BV1pjmDznE1N";
const code = readFileSync(__dirname + "/../backend/src/read.js", "utf8")
  .replace("__BV__", bv).replace("__LATEST__", "false");

const photo = n => ({img_src: "https://i0.hdslb.com/bfs/test" + n + ".jpg"});
const make = data => ({data, shadowRoot: {}, getClientRects: () => [1]});
const main = make({
  rpid: 11, mid: 1, reply_control: {is_up_top: true},
  content: {
    pictures: [photo(1), photo(2)], message: "测试[doge] #话题#",
    emote: {"[doge]": {url: "https://i0.hdslb.com/bfs/emote/doge.png"}}
  }
});
const child = make({rpid: 12, parent: 11, mid: 2, content: {pictures: [photo(3)]}});
const replies = {shadowRoot: {querySelectorAll: s => s === "bili-comment-reply-renderer" ? [child] : []}};
const thread = {scrollIntoView() {}, shadowRoot: {querySelector: s => s === "bili-comment-renderer" ? main : replies}};
let end = null;
const page = {host: {}, querySelector: s => s === "#end" ? end : s.startsWith("#") ? null : thread, querySelectorAll: () => [thread]};
const context = {
  location: new URL("https://www.bilibili.com/video/" + bv),
  window: {__INITIAL_STATE__: {videoData: {bvid: bv, stat: {reply: 2}, owner: {mid: 1}}}},
  document: {querySelector: s => s === "h1" ? {innerText: "测试"} : {shadowRoot: page}}
};
const {rows} = JSON.parse(JSON.stringify(runInNewContext(code, context)));
assert.equal(rows.length, 2);
assert.deepEqual(rows[0].media.pictures, [photo(1).img_src, photo(2).img_src]);
assert.equal(rows[0].media.emotes[0].name, "[doge]");
assert.deepEqual(rows[0].media.tags, ["置顶", "UP主", "#话题#"]);
assert.equal(rows[1].body, "[图片]");
assert.equal(rows[1].root, "11");
assert.deepEqual(rows[1].media.pictures, [photo(3).img_src]);
console.log("通过：多图配文、纯图楼中楼、话题、表情、作者、置顶");
const read = () => runInNewContext(code, context);
assert.equal(read().rows.length, 0);
child.data.like = 4;
assert.equal(read().rows[0].likes, 4);
main.data.content.pictures.push(photo(4));
assert.equal(read().rows[0].media.pictures.length, 3);
end = {textContent: "没有更多评论", getClientRects: () => []};
assert.equal(read().at_end, false);
end.getClientRects = () => [1];
assert.equal(read().at_end, true);
page.host = {};
assert.equal(read().rows.length, 2);
console.log("通过：增量传输、点赞和配图变化、可见末尾、重新采集");

// A real replies renderer reuses one button for page 3 and later.
let clicks = 0;
const next = {textContent:"下一页",getClientRects:()=>[1],hasAttribute:()=>false,
  classList:{contains:()=>false},scrollIntoView(){},click(){ clicks++; }};
let children = [child];
replies.shadowRoot.querySelectorAll = s => s === "bili-comment-reply-renderer" ? children : [next];
main.data.rcount = 1027;
page.host = {};
for (let i = 0; i < 8; i++) {
  children = Array.from({length:10},(_,j)=>make({rpid:1000+i*10+j,mid:3,parent:11,content:{message:"回复"}}));
  assert.equal(read().action,"翻看楼中楼");
  assert.equal(read().at_end,false);
  assert.equal(clicks,i+1);
}
page.host = {};
const resume = () => runInNewContext(code.replace("/*resume*/{}",'{"11":1027}'), context);
assert.equal(resume().skipped["11"],1027);
assert.equal(clicks,8);
main.data.rcount++;
assert.equal(resume().action,"翻看楼中楼");
assert.equal(clicks,9);
console.log("通过：复用翻页按钮、同一页防重复点击、跳过已完成楼、数量变化后重读");

const numbers=[];
let current=1;
const go=n=>({...next,textContent:String(n),click(){numbers.push(n)}});
const ids=(...values)=>values.map(rpid=>make({rpid,mid:3,parent:11,content:{message:"回复"}}));
replies.shadowRoot.querySelector=()=>({textContent:String(current)});
replies.shadowRoot.querySelectorAll=s=>s==="bili-comment-reply-renderer"?children:[next,go(1),go(3)];
page.host={};
main.data.rcount=12;
children=ids(101,102);
assert.equal(read().cursors["11"].number,1);
current=2;
children=ids(103,104);
assert.equal(read().cursors["11"].number,2);
current=3;
children=ids(105,106);
const saved=read().cursors;
assert.equal(saved["11"].number,3);
const restart=()=>runInNewContext(code.replace("/*cursors*/{}",JSON.stringify(saved)),context);
page.host={};
current=1;
children=ids(101,102);
assert.equal(restart().action,"核对楼中楼断点");
assert.deepEqual(numbers,[3]);
current=3;
children=ids(105,106);
assert.equal(restart().resumed["11"],2);
page.host={};
current=1;
children=ids(101,102);
restart();
current=3;
children=ids(105,199);
assert.equal(restart().cursors["11"].number,0);
assert.deepEqual(numbers,[3,3,1]);
page.host={};
current=1;
children=ids(101,999);
assert.equal(restart().action,"翻看楼中楼");
assert.deepEqual(numbers,[3,3,1]);
page.host={};
const beforeCheck=clicks;
assert.equal(runInNewContext(code.replace("/*check*/false","true"),context).rows.length,0);
assert.equal(clicks,beforeCheck);
console.log("通过：逐页保存断点、重叠页核验、变动回退、访问检查不翻页");

// Scoping a read to one discussion must not collect or paginate other threads.
page.host = {};
const scope = {id:"11",author:"1",text:main.data.content.message};
const scoped = t => runInNewContext(code.replace("/*discussion*/null", JSON.stringify(t)), context);
const other = {shadowRoot:{querySelector:s => {
  assert.equal(s, "bili-comment-renderer", "不得展开无关楼层");
  return make({...main.data, rpid:999});
}}, scrollIntoView(){assert.fail("不得翻到其他主评论");}};
page.querySelectorAll = () => [other, thread];
main.data.rcount = 2;
children = ids(201,202);
const one = scoped(scope);
assert.equal(one.rows.map(c=>c.id).join(","), "11,201,202");
assert.equal(one.action, "");
assert.equal(scoped({...scope, author:"2"}),null);
assert.equal(scoped({...scope, text:"已改动"}),null);
page.querySelectorAll = () => [thread,thread];
assert.equal(scoped(scope), null);
console.log("通过：限定单楼、排除无关回复、拒绝作者或原文变化与重复目标");
