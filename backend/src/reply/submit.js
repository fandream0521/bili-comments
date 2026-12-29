// Only installed after a separate native confirmation and a durable claim.
// The WebView handles authentication. The site's anti-CSRF field stays on its origin.
(async ({t,aid,field,author,restricted,result,begin}) => {
  if (location.href!=="https://api.bilibili.com/x/web-interface/nav" ||
      !t.body?.trim() || !window.cookieStore) return result({state:"identity"});
  const csrf = await window.cookieStore.get("bili_jct");
  if (!csrf?.value) return result({state:"identity"});
  const body = new URLSearchParams({type:"1",oid:aid,root:t.root,parent:t.id,
    message:t.body,platform:"1",csrf:csrf.value});
  begin();
  const response = await fetch("/x/v2/reply/add", {method:"POST",body,
    mode:"same-origin",credentials:"same-origin",redirect:"error",cache:"no-store",
    signal:AbortSignal.timeout(12000)});
  if (!response.ok) return result({state:restricted(response.status)?"restricted":"unknown",
    code:response.status});
  const {code,data,message} = await response.json();
  // Return only a short plain-language explanation to the native view.
  const hint = typeof message==="string" && !/https?:|[<>=]|[a-z0-9_-]{12,}/i.test(message)
    ? message.replace(/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/g," ").trim().slice(0,120) : "";
  if (!Number.isSafeInteger(code)) return result({state:"unknown"});
  if (code!==0) return result({state:restricted(code)?"restricted":
    code===-500 || code===-504 ? "unknown":"rejected",code,hint});
  const reply = data?.reply;
  const receipt = field(data,"rpid") || field(reply,"rpid");
  if (!receipt || receipt===t.root || receipt===t.id ||
      (reply && (field(reply,"rpid")!==receipt || author(reply)!==t.owner ||
      field(reply,"oid")!==aid || field(reply,"root")!==t.root ||
      field(reply,"parent")!==t.id || reply.content?.message!==t.body)))
    return result({state:"unknown"});
  // Acknowledgement and list visibility are independent. Never repeat a POST.
  let listed=false;
  try {
    const page = async pn => {
      const res=await fetch("/x/v2/reply/reply?"+new URLSearchParams({
        type:"1",oid:aid,root:t.root,pn:String(pn),ps:"20"
      }),{mode:"same-origin",credentials:"same-origin",redirect:"error",cache:"no-store",
          signal:AbortSignal.timeout(4000)});
      if(!res.ok) return null;
      const json=await res.json();
      return json.code===0 ? json.data : null;
    };
    const check = group => group?.replies?.some(r=>field(r,"rpid")===receipt &&
      field(r,"oid")===aid && author(r)===t.owner && field(r,"root")===t.root &&
      field(r,"parent")===t.id && r.content?.message===t.body) === true;
    const first=await page(1);
    listed=check(first);
    const last=Math.ceil(first?.page?.count / first?.page?.size);
    if (!listed && Number.isSafeInteger(last) && last>1) listed=check(await page(last));
  } catch { /* Preserve a valid acknowledgement even when listing fails. */ }
  result({state:"accepted",receipt,listed});
})