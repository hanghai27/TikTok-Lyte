(function(){"use strict";typeof SuppressedError=="function"&&SuppressedError;async function k(e,t={},o){return window.__TAURI_INTERNALS__.invoke(e,t,o)}const W=/^(?:sponsored|promoted|advertisement|ad|paid partnership|sponsored post|promoted post)$/i,v={feed:0,cards:0},A=["isAd","is_ad","isAds","is_ads","isAdItem","is_ad_item","isPromoted","is_promoted","isSponsored","is_sponsored","isCommerceAd","is_commerce_ad","isEcomAd","is_ecom_ad","isLiveAd","is_live_ad","isPgcAd","is_pgc_ad"],_=["adInfo","ad_info","adItem","ad_item","adData","ad_data","promotionInfo","promotion_info","sponsorInfo","sponsor_info"],Y=/^(?:ad|promoted|sponsored)$/i,z=new RegExp(`"(?:${[...A,..._].join("|")})"\\s*:`,"i");function V(e){if(!e||typeof e!="object"||Array.isArray(e))return!1;const t=e;for(const n of A)if(t[n]===!0||t[n]===1)return!0;for(const n of _){const s=t[n];if(s&&typeof s=="object"&&Object.keys(s).length>0)return!0}const o=t.itemType??t.type;return typeof o=="string"&&Y.test(o)}function S(e){let t=0;const o=new Set,n=s=>{if(!(!s||typeof s!="object")&&!o.has(s)){if(o.add(s),Array.isArray(s)){for(let c=s.length-1;c>=0;c-=1)V(s[c])&&(s.splice(c,1),t+=1);for(const c of s)n(c);return}for(const c of Object.keys(s))n(s[c])}};return n(e),t}const X=/^\/api\/(?:v\d+\/)?(?:recommend|related|search|challenge|music|user|post|share)\//i;function T(e){try{const t=new URL(e,location.href);return t.origin===location.origin&&X.test(t.pathname)}catch{return!1}}function C(e){const t={text:e,removed:0};if(typeof e!="string"||e.length<16||e.length>8*1024*1024||!z.test(e))return t;try{const o=JSON.parse(e),n=S(o);return n?(v.feed+=Math.min(n,500),{text:JSON.stringify(o),removed:n}):t}catch{return t}}const L=['[data-e2e="recommend-list-item-container"]','[data-e2e="search-card-container"]','[data-e2e="user-post-item"]','[data-e2e="video-card"]',"article[data-e2e]",'div[class*="DivItemContainer"]','div[class*="DivVideoCard"]'].join(","),J=['[data-e2e$="-ad"]','[data-e2e*="ad-"]','[data-e2e*="-ad-"]','[data-e2e*="ads-"]','[data-e2e*="promoted"]','[data-e2e*="sponsor"]','[class*="AdLabel"]','[class*="ad-label"]','[class*="Sponsored"]','[class*="sponsored"]','[aria-label*="Sponsored" i]'].join(","),b=new WeakSet;function G(e){try{return e?.closest(L)??null}catch{return null}}function Q(e){if(e.children.length>0)return!1;const t=(e.textContent||"").replace(/\s+/g," ").trim();return t.length>0&&t.length<=24&&W.test(t)}function D(e){return b.has(e)?!1:(b.add(e),e.style.setProperty("display","none","important"),!0)}function Z(){let e=0;for(const t of document.querySelectorAll(J)){const o=G(t);o&&D(o)&&(e+=1)}for(const t of document.querySelectorAll(L)){if(b.has(t))continue;Array.from(t.querySelectorAll("span, p, strong, div")).some(Q)&&D(t)&&(e+=1)}return v.cards+=Math.min(e,500),e}const ee=`
[data-e2e="ad-banner"],
[data-e2e="ad-card"],
[data-e2e="ad-container"],
[data-e2e="ads-container"],
[data-e2e="sidebar-ad"],
[data-e2e="in-feed-ad"],
[data-e2e="search-ad-card"],
[data-e2e="promoted-video"],
[data-e2e="promoted-search-card"],
[data-e2e="video-card-ad-label"],
[class*="DivAdBanner"],
[class*="DivAdContainer"],
[class*="DivAdWrapper"],
[class*="DivAds"],
[class*="AdBanner"],
[class*="AdContainer"],
[class*="ad-banner"],
[class*="ad-container"],
[class*="ads-container"],
[class*="sponsored-post"],
[class*="SponsoredPost"],
[aria-label*="Sponsored" i],
iframe[src*="doubleclick.net"],
iframe[src*="googlesyndication.com"],
iframe[src*="googleadservices.com"],
iframe[src*="amazon-adsystem.com"] {
  display: none !important;
}
`;let O=!1;function I(e=!0){if(!e||O||!/^https?:$/.test(location.protocol))return;O=!0;const t=()=>{if(document.getElementById("tiktok-lyte-adblock-css"))return;const f=document.createElement("style");f.id="tiktok-lyte-adblock-css",f.textContent=ee,(document.head||document.documentElement)?.appendChild(f)};document.readyState==="loading"?document.addEventListener("DOMContentLoaded",t,{once:!0}):t();const o=window.fetch;window.fetch=function(d,r){const l=typeof d=="string"?d:d instanceof URL?d.href:d.url,p=o.call(this,d,r);return!l||!T(l)?p:p.then(a=>{try{const u=a.headers.get("content-type")||"";return!/json/i.test(u)||a.body===null?a:a.clone().text().then(y=>{const q=C(y);if(!q.removed)return a;const F=new Headers(a.headers);F.delete("content-length");const U=new Response(q.text,{status:a.status,statusText:a.statusText,headers:F});try{Object.defineProperty(U,"url",{value:a.url})}catch{}return U})}catch{return a}})};const n=window.XMLHttpRequest,s=new WeakMap,c=new WeakMap,P=new WeakSet,fe=n.prototype.open,ye=n.prototype.send,H=Object.getOwnPropertyDescriptor(n.prototype,"responseText"),N=Object.getOwnPropertyDescriptor(n.prototype,"response");n.prototype.open=function(d,r,l=!0,p,a){try{s.set(this,String(r)),c.delete(this)}catch{}fe.call(this,d,r,l,p,a)},n.prototype.send=function(...d){const r=this,l=s.get(r)||"";if(l&&T(l)){const p=(()=>{try{return String(r.responseType||"")}catch{return""}})(),a=p==="arraybuffer"||p==="blob";if(!a&&!P.has(r)&&(P.add(r),r.addEventListener("readystatechange",()=>{if(r.readyState===4)try{const u=r.responseType;if(u===""||u==="text"){const y=C(r.responseText);y.removed&&c.set(r,y.text)}else if(u==="json"){const y=r.response;y&&typeof y=="object"&&S(y)}}catch{}},!0)),!a)try{H?.get&&Object.defineProperty(r,"responseText",{configurable:!0,get(){const u=c.get(r);if(u!==void 0)return u;try{return H.get.call(r)}catch{return""}}}),N?.get&&Object.defineProperty(r,"response",{configurable:!0,get(){const u=c.get(r);return u!==void 0?u:N.get.call(r)}})}catch{}}ye.apply(r,d)};const K=()=>{if(!document.documentElement)return;let f=0;const d=()=>{const p=Date.now();return p-f<900?0:(f=p,Z())};d();let r=null;const l=()=>{r===null&&(r=window.setTimeout(()=>{r=null,d()},250))};try{new MutationObserver(l).observe(document.documentElement,{childList:!0,subtree:!0})}catch{}window.setTimeout(l,1e3),window.setTimeout(l,3e3),window.setTimeout(l,8e3)};document.documentElement?K():document.addEventListener("DOMContentLoaded",K,{once:!0})}const i="tiktok-lyte-hud",$="tiktok-lyte-hud-style",g="#00f2ea",w="#ff0050",te=`
#${i} {
  position: fixed;
  bottom: 24px;
  right: 24px;
  z-index: 2147483647;
  display: flex;
  align-items: center;
  gap: 9px;
  height: 46px;
  padding: 0 18px 0 14px;
  border: none;
  border-radius: 999px;
  cursor: pointer;
  font-family: "Segoe UI", system-ui, -apple-system, sans-serif;
  font-size: 13px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: #fff;
  background:
    linear-gradient(rgba(10, 10, 14, 0.72), rgba(10, 10, 14, 0.72)) padding-box,
    linear-gradient(120deg, ${g}, ${w}) border-box;
  border: 1.5px solid transparent;
  box-shadow:
    0 6px 24px rgba(0, 0, 0, 0.5),
    0 0 0 1px rgba(255, 255, 255, 0.04) inset,
    0 0 18px rgba(0, 242, 234, 0.12);
  backdrop-filter: blur(16px) saturate(1.4);
  -webkit-backdrop-filter: blur(16px) saturate(1.4);
  transition: transform 0.16s ease, box-shadow 0.2s ease;
  user-select: none;
  -webkit-user-select: none;
}
#${i}::before {
  content: "";
  position: absolute;
  inset: -1.5px;
  border-radius: inherit;
  padding: 1.5px;
  background: linear-gradient(120deg, ${g}, ${w});
  -webkit-mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  -webkit-mask-composite: xor;
  mask-composite: exclude;
  opacity: 0.55;
  pointer-events: none;
}
#${i}:hover {
  transform: scale(1.04);
  box-shadow:
    0 8px 30px rgba(0, 0, 0, 0.55),
    0 0 22px rgba(0, 242, 234, 0.35),
    0 0 22px rgba(255, 0, 80, 0.28);
}
#${i}:active { transform: scale(0.97); }
#${i}.tt-lyte-busy { cursor: wait; }
#${i}.tt-lyte-ok {
  background:
    linear-gradient(rgba(6, 26, 22, 0.78), rgba(6, 26, 22, 0.78)) padding-box,
    linear-gradient(120deg, #10d9a0, ${g}) border-box;
  box-shadow: 0 6px 24px rgba(0, 0, 0, 0.5), 0 0 22px rgba(16, 217, 160, 0.4);
}
#${i} .tt-lyte-icon { display: flex; flex: none; }
#${i} .tt-lyte-icon svg { width: 18px; height: 18px; }
#${i} .tt-lyte-label {
  white-space: nowrap;
  transition: opacity 0.15s ease;
}
#${i} .tt-lyte-spinner {
  display: none;
  width: 16px;
  height: 16px;
  flex: none;
  border-radius: 50%;
  border: 2px solid rgba(255, 255, 255, 0.25);
  border-top-color: ${g};
  border-right-color: ${w};
  animation: tt-lyte-spin 0.7s linear infinite;
}
#${i}.tt-lyte-busy .tt-lyte-spinner { display: block; }
#${i}.tt-lyte-busy .tt-lyte-icon { display: none; }
@keyframes tt-lyte-spin { to { transform: rotate(360deg); } }
`,R='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>',ne='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>',M={idle:"Tải video",busy:"Đang tải...",ok:"Đã lưu ✓",none:"Không có video"};function oe(){if(document.getElementById($))return;const e=document.createElement("style");e.id=$,e.textContent=te,(document.head||document.documentElement).appendChild(e)}function re(){const e=document.getElementById(i);if(e instanceof HTMLButtonElement)return e;const t=document.createElement("button");return t.id=i,t.type="button",t.title="Tải video đang phát",t.setAttribute("aria-label","Download playing video"),t.innerHTML=`<span class="tt-lyte-spinner" aria-hidden="true"></span><span class="tt-lyte-icon">${R}</span><span class="tt-lyte-label">${M.idle}</span>`,t.addEventListener("click",o=>{o.preventDefault(),o.stopPropagation(),B()}),document.body.appendChild(t),t}function m(e,t){e.classList.toggle("tt-lyte-busy",t==="busy"),e.classList.toggle("tt-lyte-ok",t==="ok");const o=e.querySelector(".tt-lyte-label"),n=e.querySelector(".tt-lyte-icon");o&&(o.textContent=M[t]),n&&(n.innerHTML=t==="ok"?ne:R)}function j(e,t){window.setTimeout(()=>{h||m(e,"idle")},t)}function se(e){const t=e.getBoundingClientRect();return t.width>0&&t.height>0&&t.bottom>0&&t.right>0&&t.top<window.innerHeight&&t.left<window.innerWidth}function ie(){const e=Array.from(document.querySelectorAll("video")).filter(t=>!t.paused&&!t.ended&&t.readyState>1&&se(t));return e.length?(e.sort((t,o)=>{const n=t.getBoundingClientRect(),s=o.getBoundingClientRect();return s.width*s.height-n.width*n.height}),e[0]):null}const ae='article, [data-e2e="recommend-list-item-container"], [data-e2e="browse-video"], [data-e2e="user-post-item"], [class*="DivItemContainer"], [class*="DivBrowserModeContainer"]';let h=!1;async function B(){const e=document.getElementById(i);if(!(e instanceof HTMLButtonElement)||h)return;const t=window.__tiktoklyteTools,o=ie();if(!t||typeof t.openDownloader!="function"||!o){m(e,"none"),j(e,1600);return}h=!0,m(e,"busy");try{const n=o.closest(ae),s=await t.openDownloader(null,o,n);m(e,s?"ok":"none")}catch{m(e,"none")}finally{h=!1}j(e,2e3)}function ce(){if(typeof document>"u")return;const e=()=>{oe(),re()};document.readyState==="loading"?document.addEventListener("DOMContentLoaded",e,{once:!0}):e()}function de(e){if(!(e instanceof HTMLElement))return!1;const t=e.tagName;return t==="INPUT"||t==="TEXTAREA"||t==="SELECT"||e.isContentEditable}function le(){return/mac/i.test(navigator.platform||navigator.userAgent)}function x(e=document){e.querySelectorAll?.("picture > source[src]:not([srcset])")?.forEach(o=>{const n=o.getAttribute("src");n&&o.setAttribute("srcset",n)})}let E;function ue(){E===void 0&&(E=window.setTimeout(()=>{E=void 0;try{x()}catch{}},400))}function pe(){x(),document.readyState==="loading"&&document.addEventListener("DOMContentLoaded",()=>x(),{once:!0});const e=document.documentElement||document;new MutationObserver(ue).observe(e,{childList:!0,subtree:!0})}if(!window.__tiktoklyteInjectEntryInstalled){window.__tiktoklyteInjectEntryInstalled=!0,k("settings_get").then(e=>I(e?.adblock!==!1)).catch(()=>I());try{ce()}catch{}try{pe()}catch{}document.addEventListener("keydown",e=>{if(!(e.repeat||e.altKey||!(le()?e.metaKey:e.ctrlKey))){if(!e.shiftKey&&(e.code==="Comma"||e.key===",")){e.preventDefault(),e.stopPropagation(),k("open_settings").catch(()=>{});return}de(e.target)||e.shiftKey&&e.key.toLowerCase()==="d"&&(e.preventDefault(),B())}},!0)}})();
