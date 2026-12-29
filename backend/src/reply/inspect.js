// Execute in the app's own account-status document. No page or DOM automation.
void (async (t, submit) => {
  const site = "https://api.bilibili.com/x/web-interface/nav";
  const result = value => { window.__replyResult = value; };
  if (location.href !== site || window.__replyBusy) return;
  window.__replyBusy = true;
  const id = v => (typeof v === "string" ? /^[1-9]\d*$/.test(v) :
    Number.isSafeInteger(v) && v > 0) ? String(v) : "";
  const field = (r,k) => id(r?.[k+"_str"] || r?.[k]);
  const restricted = n => [401,403,412,429,-101,-111,-352,-403,-412,-509,12015].includes(n);
  let writing = false;
  const read = async path => {
    const response = await fetch(path, {mode:"same-origin", credentials:"same-origin",
      redirect:"error", cache:"no-store", signal:AbortSignal.timeout(8000)});
    if (!response.ok) throw response.status;
    const json = await response.json();
    if (json.code !== 0) throw json.code;
    return json.data;
  };
  try {
    const view = await read("/x/web-interface/view?bvid="+encodeURIComponent(t.bv));
    const aid = field(view,"aid");
    if (!aid || view.bvid !== t.bv || view.rights?.no_reply === 1)
      return result({state:"unavailable"});
    const parent = row => field(row, "parent") || field(row,"root");
    const author = row => id(row?.member?.mid || row?.mid);
    const matches = row => field(row,"oid")===aid && row.type===1 &&
      field(row,"rpid")===t.id && author(row)===t.author && row.content?.message===t.text &&
      (row.state===undefined || row.state===0);
    const page = n => read("/x/v2/reply/reply?"+new URLSearchParams({
      type:"1",oid:aid, root:t.root, pn:String(n),ps:"20"
    }));
    let found = false;
    // Do not post if the target is missing or on an unverified page.
    for (let n=1; n<=5; ++n) {
      const group = await page(n);
      const root = group?.root;
      if (field(root,"rpid")!==t.root || field(root,"oid")!==aid ||
          field(root,"root") || field(root,"parent") || root.type!==1 ||
          root.content?.message!==t.rootText || author(root)!==t.rootAuthor)
        return result({state:"unavailable"});
      const replies = Array.isArray(group.replies) ? group.replies : [];
      if (replies.some(r => author(r) === t.owner && parent(r)===t.id))
        return result({state:"duplicate"});
      const row = t.id===t.root ? root : replies.find(r=>field(r,"rpid")===t.id &&
        field(r,"root")===t.root && parent(r)===t.parent);
      if (row) {
        found = matches(row) && row.reply_control?.is_restriction !== true;
        break;
      }
      if (!replies.length || n*20 >= group.page?.count) break;
      await new Promise(resolve => setTimeout(resolve, 700));
    }
    if (!found) return result({state:"unavailable"});
    const me = await read("/x/web-interface/nav");
    if (me?.isLogin!==true || id(me.mid)!==t.owner || location.href!==site)
      return result({state:"identity"});
    if (!submit) return result({state:"ready"});
    await submit({t,aid,field,author,restricted,result,begin:()=>{writing=true;}});
  } catch (err) {
    result({state:writing?"unknown":restricted(err)?"restricted":"unavailable",
      code:Number.isSafeInteger(err)?err:null});
  }
})(/*target*/null, /*submit*/null)