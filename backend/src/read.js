(() => {
  if (location.origin !== "https://www.bilibili.com") return null;
  const festival = location.pathname.startsWith("/festival/");
  const bv = festival ? new URLSearchParams(location.search).get("bvid") :
    location.pathname.match(/^\/video\/(BV[A-Za-z0-9]{10})(?:\/|$)/)?.[1];
  if (!bv || bv !== "__BV__") return null;
  const page = document.querySelector("bili-comments")?.shadowRoot;
  if (!page?.querySelector("bili-comment-thread-renderer")) {
    document.querySelector("video")?.pause();
    const host = document.querySelector("bili-comments") || document.querySelector("#commentapp");
    if(host) host.scrollIntoView({block:"center",inline:"nearest"});
    else window.scrollTo(0,900);
  }
  if (!page) return null;
  const title = festival ? document.querySelector(".video-toobar_title")?.textContent?.trim() :
    document.querySelector("h1")?.innerText?.trim() || document.title.split("_哔哩哔哩")[0];
  if (festival && (!title || document.querySelectorAll("bili-comments").length !== 1 ||
      title !== document.querySelector(".bpx-player-top-left-title")?.textContent?.trim())) return null;
  const gate = !!page.querySelector("#limit-mask-tip")?.textContent.includes("登录");
  const info = window.__INITIAL_STATE__?.videoData;
  if (info?.bvid && info.bvid !== bv) return null;
  const total = info?.bvid === bv && Number.isInteger(info?.stat?.reply) ? info.stat.reply : null;
  const rows = [];
  // A fresh navigation creates a new host. Keep changes (including like or media
  // changes), without transferring the entire growing list on every read.
  // Paginated nodes may disappear; don't keep every old page's text in memory.
  const sent = page.host.readerSentRows ??= new WeakMap();
  const id = val => val && val !== "0" ? String(val) : "";
  const add = (node, root) => {
    const d = node?.data;
    if (!d || !node.shadowRoot || !node.getClientRects().length) return;
    const cid = id(d.rpid_str || d.rpid);
    if (!cid) return;
    const time = d.ctime ? new Date(d.ctime*1000+28800000).toISOString().slice(0,19).replace("T"," ") : "";
    const content = d.content || {};
    const pictures = (Array.isArray(content.pictures) ? content.pictures : [])
      .map(pic => pic?.img_src).filter(url => typeof url === "string" && url).slice(0, 9);
    const emotes = Object.entries(content.emote || {}).filter(([key, value]) =>
      typeof value?.url === "string" && value.url && content.message?.includes(key)).map(([name, value]) => ({name, url:value.url}))
      .sort((a,b) => content.message.indexOf(a.name) - content.message.indexOf(b.name)).slice(0, 24);
    const tags = [
      d.reply_control?.is_up_top && "置顶",
      id(d.mid) && id(d.mid) === id(info?.owner?.mid) && "UP主",
      d.up_action?.like && "UP主觉得很赞",
      d.reply_control?.up_reply && "UP主回复",
      d.reply_control?.is_hot && "热评",
      ...(Array.isArray(d.card_label) ? d.card_label.map(label => label?.text_content) : []),
      ...(content.message?.match(/#[^#\r\n]{1,36}#/gu) || [])
    ].filter(t => typeof t === "string" && t.trim() && t.length <= 40);
    const row = {media:{pictures,emotes,tags:[...new Set(tags)].slice(0,12)},id:cid,uid:id(d.member?.mid || d.mid),name:d.member?.uname||"",
      body:d.content?.message || (d.content?.pictures?.length ? "[图片]" : "[无文字]"),
      root:id(d.root_str || d.root) || root,parent:id(d.parent_str || d.parent),
      time,likes:Number(d.like)||0};
    const fingerprint = JSON.stringify(row);
    if (sent.get(node) !== fingerprint) {
      rows.push(row);
      sent.set(node,fingerprint);
    }
  };
  const scope = /*discussion*/null;
  const threads = [...page.querySelectorAll("bili-comment-thread-renderer")].filter(t => {
    if (!scope) return true;
    const d = t.shadowRoot?.querySelector("bili-comment-renderer")?.data;
    return d && id(d.rpid_str || d.rpid) === scope.id &&
      id(d.member?.mid || d.mid) === scope.author && d.content?.message === scope.text;
  });
  if (scope && threads.length !== 1) return null;
  const first = threads[0]?.shadowRoot?.querySelector("bili-comment-renderer")?.data;
  const aid = id(info?.aid || first?.oid);
  if (festival && (!aid || first?.type !== 1)) return null;
  if (aid && (page.host.readerAid ??= aid) !== aid) return null;
  const owner = id(info?.owner?.mid);
  if (/*check*/false) return {bv,title,total,gate,rows,aid,owner};
  // Use the site's sort control once. Guests may only see the default preview.
  let latest = false;
  if (__LATEST__ && !gate && threads.length) {
    const sort = page.querySelector("bili-comments-header-renderer")?.shadowRoot?.querySelector("#sort-actions");
    const button = [...(sort?.querySelectorAll("bili-text-button") || [])]
      .find(el => el.textContent.trim() === "最新" && el.getClientRects().length);
    if (button && sort.classList.contains("hot") && !page.host.dataset.readerSorted) {
      page.host.dataset.readerSorted = "1";
      (button.shadowRoot?.querySelector("button") || button).click();
      return null;
    }
    latest = !!button && !sort.classList.contains("hot");
  }
  // A pagination button can live through many pages. Identify the visible
  // batch by its reply IDs, including the difference between preview and page 1.
  const clicked = page.host.readerClicks ??= new Map();
  const known = page.host.readerCounts ??= new Map();
  const resume = page.host.readerResume ??= new Map(Object.entries(/*resume*/{}));
  const expected = {}, skipped = {}, cursors = {}, resumed = {};
  const bookmarks = page.host.readerBookmarks ??= new Map(Object.entries(/*cursors*/{}));
  const paging = page.host.readerPaging ??= new Map();
  const same = (a,b) => a.length===b.length && a.every((x,i)=>x===b[i]);
  const settled = page.host.readerSettled ??= new WeakMap();
  let next = null, pending = false;
  const now = Date.now();
  for (const t of threads) {
    const main = t.shadowRoot?.querySelector("bili-comment-renderer");
    const root = id(main?.data?.rpid_str || main?.data?.rpid);
    if (!root || (aid && id(main.data.oid) !== aid)) continue;
    const count = main.data.rcount;
    const stable = settled.get(t);
    if (threads.length>100 && stable?.root===root && stable.count===count &&
        stable.likes===main.data.like && stable.data===main.data && now-stable.at<30000) continue;
    if (Number.isSafeInteger(count) && count >= 0 && known.get(root) !== count) {
      known.set(root,count);
      expected[root]=count;
      if (resume.get(root) === count) skipped[root]=count;
      else resume.delete(root);
    }
    add(main,"");
    const subs = t.shadowRoot?.querySelector("bili-comment-replies-renderer")?.shadowRoot;
    if (!subs) {
      if (count===0) settled.set(t,{root,count,likes:main.data.like,data:main.data,at:now});
      continue;
    }
    const children=[...subs.querySelectorAll("bili-comment-reply-renderer")];
    for (const child of children) add(child,root);
    if (resume.has(root) || (children.length===count && children.every(c=>c.data && c.getClientRects().length))) {
      settled.set(t,{root,count,likes:main.data.like,data:main.data,at:now});
      continue;
    }
    if (gate || next || pending) continue;
    const buttons = [...subs.querySelectorAll("#view-more bili-text-button,button,bili-text-button,a,.next")]
      .filter(b=>b.getClientRects().length && !b.hasAttribute("disabled") && !b.classList.contains("disabled"));
    let btn = buttons.find(b=>/^(点击查看|展开更多回复|查看更多回复|下一页)$/.test(b.textContent.trim()));
    const ids=children.map(c=>id(c.data?.rpid_str||c.data?.rpid)).filter(Boolean);
    // Only use visible page controls. A preview is never a numbered page.
    const active = subs.querySelector?.('[aria-current="page"],.pagination .active,.page-item.active,.pagination-item.active,#pagination .active');
    const number = Number(active?.textContent?.trim());
    if (Number.isSafeInteger(number) && number>0 && ids.length && ids.length===children.length &&
        new Set(ids).size===ids.length && children.every(c=>c.shadowRoot && c.getClientRects().length) &&
        Number.isSafeInteger(count) && count>0) {
      let mark = bookmarks.get(root);
      let prev = paging.get(root);
      const go = n => buttons.find(b=>b.textContent.trim()===String(n));
      if (mark && (mark.count!==count || (number===1 && !same(mark.first,ids)))) {
        bookmarks.delete(root);
        mark=null;
        cursors[root]={number:0,count,first:[],last:[]};
      }
      if (number===1 && mark?.number>2 && go(mark.number)) {
        btn=go(mark.number);
        paging.set(root,{jump:mark.number,first:ids,number:1,last:ids});
      } else if (prev?.jump && number===prev.jump) {
        if (same(prev.first,ids)) { pending=true; continue; }
        bookmarks.delete(root);
        if (mark && same(mark.last,ids)) {
          resumed[root]=(number-2)*ids.length;
          paging.set(root,{...mark,jump:0});
        } else {
          paging.delete(root);
          cursors[root]={number:0,count,first:[],last:[]};
          if (go(1)) btn=go(1);
        }
      } else if (btn?.textContent.trim()==="下一页" &&
          (number===1 || (prev && number===prev.number+1 && prev.first.length===ids.length && !same(prev.last,ids)))) {
        const cursor={number,count,first:number===1?ids:prev.first,last:ids};
        if (!prev || number!==prev.number || !same(prev.last,ids)) {
          paging.set(root,cursor);
          cursors[root]=cursor;
        }
      }
    }
    if (!btn) continue;
    const key = root + ":" + btn.textContent.trim() + ":" + ids.join(",");
    if (!clicked.has(key)) next={btn,key};
    else if (now-clicked.get(key)<4000) pending=true;
  }
  let action = "";
  if (!gate && threads.length) {
    if (next) {
      const {btn,key}=next;
      btn.scrollIntoView({block:"center"});
      clicked.set(key,now);
      (btn.shadowRoot?.querySelector("button") || btn).click();
      action=/^\d+$/.test(btn.textContent.trim())?"核对楼中楼断点":btn.textContent.trim()==="下一页"?"翻看楼中楼":"展开楼中楼";
    } else if (pending) {
      action="等待回复加载";
    } else if (!scope) {
      threads.at(-1).scrollIntoView({block:"center"});
      action="加载后续评论";
    }
  }
  const end = page.querySelector("#end");
  const at_end = !next && !pending && !gate && !!end?.getClientRects().length && end.textContent.includes("没有更多评论");
  return {bv,title,total,gate,rows,action,latest,at_end,aid,owner,expected,skipped,cursors,resumed};
})()
