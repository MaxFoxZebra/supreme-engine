/* The assistant: a conversation inside CV Studio, answered on a plan the user
   already has: by the Claude Code they installed and signed in to themselves,
   or by ChatGPT (src-tauri/crates/app/src/assistant). It works only through
   CV Studio's own tools, so what it changes shows up in the page, the list
   and the review like any AI client's change.

   States, in order: checking, nobody signed in (or choosing), ready. A
   message starts a turn on the server; this reads the turn's events until it
   ends. */
const ASST={open:false, st:null, turn:null, after:0, timer:null, msgs:[], login:null, pick:false};
const ASST_INSTALL="https://code.claude.com/docs/en/setup";
const ASST_USAGE="https://chatgpt.com/settings/usage";
const ASST_SUGGEST=["Which applications need a follow-up?","How is my job search going?",
  "Tailor my CV for my latest application"];
const ASST_PLAN={pro:"Pro",max:"Max",team:"Team",enterprise:"Enterprise"};
const ASST_NAME={claude:"Claude",chatgpt:"ChatGPT"};

function asstShow(on){
  ASST.open=on; $("#asst").hidden=!on;
  $("#btn-asst").setAttribute("aria-expanded",String(on));
  if(on){ asstStatus(); setTimeout(()=>{ const i=$("#asst-in"); if(i&&!$("#asst-form").hidden) i.focus() },0) }
}
async function asstStatus(){
  try{ ASST.st=await api("/api/assistant") }catch(e){ ASST.st={error:e.message,claude:{},chatgpt:{}} }
  asstDraw();
  return ASST.st;
}
const asstReady=st=>!!(st&&!st.error&&st[st.use].signed_in);

/* The model's text, as text: bold and code, nothing that could run. */
function asstText(s){
  return esc(s).replace(/`([^`\n]+)`/g,"<code>$1</code>").replace(/\*\*([^*\n]+)\*\*/g,"<b>$1</b>");
}
function asstMsg(m){
  if(m.role==="you") return '<div class="asst-msg you" data-noi18n>'+esc(m.text)+'</div>';
  if(m.role==="claude") return '<div class="asst-msg claude" data-noi18n>'+asstText(m.text)+'</div>';
  if(m.role==="tool") return '<div class="asst-tool '+m.state+'"><i></i>'+esc(t("Used"))+' <code>'+esc(m.name)+'</code>'+
    (m.detail?' <span data-noi18n>'+esc(m.detail)+'</span>':'')+'</div>';
  if(m.role==="error") return '<div class="asst-err" role="alert">'+esc(tx(m.text))+
    (m.limit?' <a href="'+ASST_USAGE+'" target="_blank" rel="noopener">'+esc(t("Manage usage"))+'</a>':'')+'</div>';
  return '<div class="asst-wait">'+esc(t(m.text))+'</div>';
}

/* Who can answer, each with the one button it needs: sign in, or use. */
function asstChoice(st){
  const c=st.claude, g=st.chatgpt, wait=ASST.login;
  const act=(who,label,main)=>'<button type="button" class="'+(main?"pbtn":"obtn")+'" '+
    (st[who].signed_in?"data-asst-use":"data-asst-login")+'="'+who+'">'+esc(label)+'</button>';
  const finish=who=>wait===who?'<p>'+esc(t("Finish signing in on the page that opened in your browser."))+'</p>':'';
  return '<div class="asst-card"><h4>'+esc(t("Who should answer?"))+'</h4>'+
    '<p>'+esc(t("It runs on a plan you already have. The sign-in page is theirs, and CV Studio never sees your password."))+'</p>'+
    '<div class="asst-who"><b>ChatGPT</b><span>'+esc(t("Uses your ChatGPT plan."))+'</span>'+
      act("chatgpt",g.signed_in?t("Use {name}",{name:"ChatGPT"}):t("Continue with ChatGPT"),!g.signed_in||st.use!=="claude")+
      (g.signed_in?'<button type="button" class="obtn" data-asst-logout>'+esc(t("Sign out"))+'</button>':'')+
      finish("chatgpt")+(g.error&&!g.signed_in?'<p class="asst-err" role="alert">'+esc(tx(g.error))+'</p>':'')+'</div>'+
    '<div class="asst-who"><b>Claude</b><span>'+esc(t("Uses your Claude Pro or Max plan, through Claude Code."))+'</span>'+
      (c.installed?act("claude",c.signed_in?t("Use {name}",{name:"Claude"}):t("Sign in with Claude"),!c.signed_in||st.use==="claude")
        :'<p>'+esc(t("Claude Code is not installed."))+' <a href="'+ASST_INSTALL+'" target="_blank" rel="noopener">'+
          esc(t("How to install Claude Code"))+'</a></p>'+
          '<button type="button" class="obtn" data-asst-check>'+esc(t("Check again"))+'</button>')+
      finish("claude")+(c.error?'<p class="asst-err" role="alert">'+esc(tx(c.error))+'</p>':'')+'</div></div>';
}

function asstDraw(){
  const st=ASST.st, body=$("#asst-body"), form=$("#asst-form");
  const ready=asstReady(st), onGpt=ready&&st.use==="chatgpt", ask=ready&&!ASST.pick&&!(onGpt&&!st.chatgpt.told);
  form.hidden=!ask;
  $("#asst-new").hidden=!(ask&&(ASST.msgs.length||st.has_session));
  $("#asst-by").textContent=ready?t("with {name}",{name:ASST_NAME[st.use]}):"";
  if(!st){ body.innerHTML='<div class="asst-wait">'+esc(t("Checking…"))+'</div>'; return }
  if(st.error){
    body.innerHTML='<div class="asst-card"><p>'+esc(tx(st.error))+'</p>'+
      '<button type="button" class="obtn" data-asst-check>'+esc(t("Check again"))+'</button></div>';
  }else if(!ready||ASST.pick){
    body.innerHTML=asstChoice(st);
  }else if(!ask){
    /* Said once, before the first message: whose plan this runs on. */
    body.innerHTML='<div class="asst-card" role="status"><h4>'+esc(t("You're using your ChatGPT plan"))+'</h4>'+
      '<p>'+esc(t("What you ask here counts towards your plan's usage. You can see it and disconnect CV Studio in ChatGPT's settings."))+'</p>'+
      '<button type="button" class="pbtn" data-asst-told>'+esc(t("Got it"))+'</button>'+
      '<a href="'+ASST_USAGE+'" target="_blank" rel="noopener">'+esc(t("Manage usage"))+'</a></div>';
  }else if(!ASST.msgs.length){
    body.innerHTML='<div class="asst-card"><h4>'+esc(t("Ask about your CV or your applications"))+'</h4>'+
      '<p>'+esc(t("It works through CV Studio's own tools. Every change it makes shows up for you to keep or undo."))+'</p>'+
      '<div class="asst-sugg">'+ASST_SUGGEST.map(s=>'<button type="button" data-asst-say="'+esc(s)+'">'+esc(t(s))+'</button>').join("")+'</div></div>';
  }else{
    body.innerHTML=ASST.msgs.map(asstMsg).join("")+
      (ASST.turn&&!ASST.msgs.some(m=>m.turn===ASST.turn&&m.role!=="you")?
        '<div class="asst-wait">'+esc(t("Thinking…"))+'</div>':'');
    body.scrollTop=body.scrollHeight;
  }
  if(!ask) return;
  const plan=ASST_PLAN[st.claude.plan], models=onGpt?st.chatgpt.models:[], pick=$("#asst-model");
  $("#asst-note").innerHTML=(onGpt?esc(t("Using ChatGPT plan"))+' · <a href="'+ASST_USAGE+'" target="_blank" rel="noopener">'+esc(t("Manage usage"))+'</a>'
    :esc(plan?t("Claude {plan} plan",{plan}):t("Your Claude plan")))+
    ' · <button type="button" class="asst-link" data-asst-pick>'+esc(t("Change"))+'</button>';
  pick.hidden=models.length<2;
  pick.innerHTML=models.map(m=>'<option value="'+esc(m.id)+'">'+esc(m.name)+'</option>').join("");
  if(models.length) pick.value=st.chatgpt.model;
  $("#asst-stop").hidden=!ASST.turn;
  $("#asst-send").disabled=!!ASST.turn;
}

async function asstChoose(what){
  try{ await post("/api/assistant/choose",what) }catch(e){ return toast(tx(e.message),true) }
  if(what.use&&what.use!==ASST.st.use){ ASST.msgs=[]; ASST.turn=null; clearTimeout(ASST.timer) }
  ASST.pick=false; await asstStatus();
}
$("#asst").addEventListener("click",e=>{
  const b=e.target.closest("button"); if(!b) return;
  if(b.hasAttribute("data-asst-check")){ ASST.st=null; asstDraw(); asstStatus() }
  else if(b.hasAttribute("data-asst-pick")){ ASST.pick=true; asstDraw() }
  else if(b.hasAttribute("data-asst-told")) asstChoose({told:true});
  else if(b.hasAttribute("data-asst-logout")) asstLogout();
  else if(b.dataset.asstUse) asstChoose({use:b.dataset.asstUse});
  else if(b.dataset.asstLogin) asstLogin(b.dataset.asstLogin);
  else if(b.dataset.asstSay) asstSend(t(b.dataset.asstSay));
});
$("#asst-model").onchange=e=>asstChoose({model:e.target.value});

/* The sign-in page opens in the browser; this asks again every two seconds,
   for as long as the page may take, until it says yes or no. */
async function asstLogin(who){
  try{ await post("/api/assistant/login",{with:who}) }catch(e){ return toast(tx(e.message),true) }
  ASST.login=who; asstDraw();
  clearInterval(ASST.loginTimer);
  const until=Date.now()+300000;
  ASST.loginTimer=setInterval(async()=>{
    const st=await asstStatus();
    if(ASST.login!==who) return;
    const done=!st.error&&st[who].signed_in, over=who==="chatgpt"&&!st.error&&!st.chatgpt.waiting;
    if(!done&&!over&&Date.now()<until) return;
    clearInterval(ASST.loginTimer); ASST.login=null;
    if(done) return asstChoose({use:who});
    asstDraw();
  },2000);
}
async function asstLogout(){
  let r;
  try{ r=await post("/api/assistant/logout",{}) }catch(e){ return toast(tx(e.message),true) }
  if(!r.told) toast(t("Signed out here, but ChatGPT could not be told. You can disconnect CV Studio in ChatGPT's settings too."),true);
  if(ASST.st.use==="chatgpt"){ ASST.msgs=[]; ASST.turn=null; clearTimeout(ASST.timer) }
  await asstStatus();
}

async function asstSend(text){
  text=String(text||"").trim();
  if(!text||ASST.turn) return;
  let r;
  try{ r=await post("/api/assistant/ask",{prompt:text}) }catch(e){ return toast(tx(e.message),true) }
  ASST.turn=r.turn; ASST.after=0;
  ASST.msgs.push({role:"you",text,turn:r.turn});
  $("#asst-in").value="";
  asstDraw();
  clearTimeout(ASST.timer); asstPoll();
}

async function asstPoll(){
  const turn=ASST.turn; if(!turn) return;
  let r;
  try{ r=await api("/api/assistant/events?turn="+encodeURIComponent(turn)+"&after="+ASST.after) }
  catch(e){ ASST.timer=setTimeout(asstPoll,1500); return }
  if(turn!==ASST.turn) return;
  ASST.after=r.next;
  let signedOut=false;
  for(const ev of r.events){
    if(ev.kind==="text") ASST.msgs.push({role:"claude",text:ev.text,turn});
    else if(ev.kind==="tool") ASST.msgs.push({role:"tool",id:ev.id,name:ev.name,detail:ev.detail,state:"run",turn});
    else if(ev.kind==="tool_done"){ const m=ASST.msgs.find(x=>x.role==="tool"&&x.id===ev.id); if(m) m.state=ev.error?"err":"ok" }
    else if(ev.kind==="error"){ ASST.msgs.push({role:"error",text:ev.text,limit:ev.limit,turn}); signedOut=signedOut||!!ev.signed_out }
    else if(ev.kind==="stopped") ASST.msgs.push({role:"note",text:"Stopped.",turn});
  }
  if(r.done){
    ASST.turn=null;
    ASST.msgs.forEach(m=>{ if(m.role==="tool"&&m.state==="run") m.state="err" });
    /* What it changed, the app picks up now rather than at the next tick. */
    if(typeof pulse==="function") pulse();
    if(signedOut) asstStatus();
  }else ASST.timer=setTimeout(asstPoll,700);
  asstDraw();
}

$("#btn-asst").onclick=()=>asstShow(!ASST.open);
$("#asst-close").onclick=()=>{ asstShow(false); $("#btn-asst").focus() };
$("#asst-form").onsubmit=e=>{ e.preventDefault(); asstSend($("#asst-in").value) };
$("#asst-in").onkeydown=e=>{
  if(e.key==="Enter"&&!e.shiftKey&&!e.isComposing){ e.preventDefault(); asstSend(e.target.value) }
};
$("#asst-stop").onclick=()=>post("/api/assistant/stop",{}).catch(e=>toast(tx(e.message),true));
$("#asst-new").onclick=async()=>{
  try{ await post("/api/assistant/reset",{}) }catch(e){ return toast(tx(e.message),true) }
  ASST.msgs=[]; ASST.turn=null; clearTimeout(ASST.timer); await asstStatus();
};
$("#asst").addEventListener("keydown",e=>{
  if(e.key==="Escape"&&!e.defaultPrevented){ e.preventDefault(); e.stopPropagation(); $("#asst-close").click() }
});
