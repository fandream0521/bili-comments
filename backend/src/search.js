(() => {
  if (location.origin !== "https://search.bilibili.com" || document.readyState === "loading") return null;
  const rows = [];
  const seen = new Set();
  for (const link of document.querySelectorAll('a[href*="/video/BV"]')) {
    const dest = new URL(link.href, location.href);
    if (dest.hostname !== "www.bilibili.com") continue;
    const bv = dest.pathname.match(/^\/video\/(BV[A-Za-z0-9]{10})(?:\/|$)/)?.[1];
    if (!bv || seen.has(bv)) continue;
    const card = link.closest('.bili-video-card, .video-item, .bili-video-card__wrap') || link;
    const heading = card.querySelector("h3, .bili-video-card__info--tit");
    const title = (heading?.title || heading?.textContent || link.title || link.querySelector("img")?.alt || "").trim();
    if (!title) continue;
    const read = selector => card.querySelector(selector)?.textContent?.trim() || "";
    const owner = read(".bili-video-card__info--author, .up-name");
    const date = read(".bili-video-card__info--date, .time").replace(/^[·•\s]+/,"");
    const duration = read(".bili-video-card__stats__duration, .duration");
    rows.push({bv,title,owner,date,duration});
    seen.add(bv);
  }
  const body = document.body?.innerText || "";
  if (!rows.length) {
    if (/安全验证|请完成验证|访问过于频繁|访问异常/.test(body)) return {rows,error:"B 站要求验证或限制了访问，请稍后再试"};
    if (!/没有找到|没有相关|未找到|暂无结果|没有搜到|没有搜索到|换个关键词/.test(body)) return null;
  }
  const next = [...document.querySelectorAll("button")].find(b => b.innerText.trim()==="下一页");
  return {rows, more:next ? !next.disabled && !next.classList.contains("disabled") : rows.length >= 20};
})()
