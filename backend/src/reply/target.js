(() => {
  const t=/*target*/null;
  if(location.origin!=="https://www.bilibili.com" || location.pathname.split("/")[2]!==t.bv)return null;
  document.querySelector("video")?.pause();
  const host=document.querySelector("bili-comments"), page=host?.shadowRoot;
  const threads=[...(page?.querySelectorAll("bili-comment-thread-renderer")||[])];
  if(!threads.length){
    (host||document.querySelector("#commentapp"))?.scrollIntoView({block:"center"});
    return null;
  }
  const title=document.querySelector("h1")?.innerText.trim()||"";
  const result={bv:t.bv,title,gate:false,rows:[]};
  if(page.querySelector("#limit-mask-tip")?.innerText?.includes("登录"))return {...result,gate:true};
  const id=n=>n && n!=="0"?String(n):"";
  let target;
  for(const thread of threads){
    const main=thread.shadowRoot?.querySelector("bili-comment-renderer");
    const d=main?.data;
    if(!d || !main.getClientRects().length || id(d.member?.mid||d.mid)!==t.author)continue;
    const cid=id(d.rpid_str||d.rpid);
    if((t.id && cid!==t.id)||d.content?.message!==t.text)continue;
    const time=d.ctime?new Date(d.ctime*1000+28800000).toISOString().slice(0,19).replace("T"," "):"";
    result.rows.push({id:cid,uid:t.author,name:d.member?.uname||"",body:d.content.message,
      root:id(d.root_str||d.root),parent:id(d.parent_str||d.parent),time,likes:Number(d.like)||0});
    target=main;
  }
  if(target){
    target.scrollIntoView({block:"center"});
    return result;
  }
  // Never open a discussion or export unrelated rows.
  if(!host.dataset.singleScroll || Date.now()-Number(host.dataset.singleScroll)>2000){
    host.dataset.singleScroll=String(Date.now());
    threads.at(-1).scrollIntoView({block:"center"});
  }
  return null;
})()