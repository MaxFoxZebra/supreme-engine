/* The assistant: a conversation inside CV Studio, answered by the Claude Code
   the user installed and signed in to themselves (studio_core/assistant.py).
   It works only through CV Studio's own tools, so what it changes shows up
   in the page, the list and the review like any AI client's change.

   States, in order: checking, not installed, signed out, ready. A message
   starts a turn on the server; this reads the turn's events until it ends. */
const ASST={open:false, st:null, turn:null, after:0, timer:null, msgs:[], login:null};
const ASST_INSTALL="https://code.claude.com/docs/en/setup";
const ASST_SUGGEST=["Which applications need a follow-up?","How is my job search going?",
  "Tailor my CV for my latest application"];
const ASST_PLAN={pro:"Pro",max:"Max",team:"Team",enterprise:"Enterprise"};

function asstShow(on){
  ASST.open=on; $("#asst").hidden=!on;
  $("#btn-asst").setAttribute("aria-expanded",String(on));
  if(on){ asstStatus(); setTimeout(()=>{ const i=$("#asst-in"); if(i&&!$("#asst-form").hidden) i.focus() },0) }
}
async function asstStatus(){
  try{ ASST.st=await api("/api/assistant") }catch(e){ ASST.st={error:e.message} }
  asstDraw();
  return ASST.st;
}

/* The model's text, as text: bold and code, nothing that could run. */
function asstText(s){
  return esc(s).replace(/`([^`\n]+)`/g,"<code>$1</code>").replace(/\*\*([^*\n]+)\*\*/g,"<b>$1</b>");
}
function asstMsg(m){
  if(m.role==="you") return '<div class="asst-msg you" data-noi18n>'+esc(m.text)+'</div>';
  if(m.role==="claude") return '<div class="asst-msg claude" data-noi18n>'+asstText(m.text)+'</div>';
  if(m.role==="tool") return '<div class="asst-tool '+m.state+'"><i></i>'+esc(t("Used"))+' <code>'+esc(m.name)+'</code>'+
    (m.detail?' <span data-noi18n>'+esc(m.detail)+'</span>':'')+'</div>';
  if(m.role==="error") return '<div class="asst-err" role="alert">'+esc(tx(m.text))+'</div>';
  return '<div class="asst-wait">'+esc(t(m.text))+'</div>';
}

function asstDraw(){
  const st=ASST.st, body=$("#asst-body"), form=$("#asst-form");
  const ready=!!(st&&st.installed&&st.signed_in);
  form.hidden=!ready;
  $("#asst-new").hidden=!(ready&&(ASST.msgs.length||st.has_session));
  if(!st){ body.innerHTML='<div class="asst-wait">'+esc(t("Checking Claude…"))+'</div>'; return }
  if(st.error&&!st.installed){
    body.innerHTML='<div class="asst-card"><p>'+esc(tx(st.error))+'</p>'+
      '<button type="button" class="obtn" data-asst-check>'+esc(t("Check again"))+'</button></div>';
  }else if(!st.installed){
    body.innerHTML='<div class="asst-card"><h4>'+esc(t("Claude Code is not installed."))+'</h4>'+
      '<p>'+esc(t("The assistant runs on the Claude Code you install and sign in to yourself, on your own Claude plan."))+'</p>'+
      '<a href="'+ASST_INSTALL+'" target="_blank" rel="noopener">'+esc(t("How to install Claude Code"))+'</a>'+
      '<button type="button" class="obtn" data-asst-check>'+esc(t("Check again"))+'</button></div>';
  }else if(!st.signed_in){
    body.innerHTML='<div class="asst-card"><h4>'+esc(t("Sign in to use the assistant"))+'</h4>'+
      '<p>'+esc(t("Uses your Claude Pro or Max plan. The sign-in page is Anthropic's, and CV Studio never sees your password."))+'</p>'+
      '<button type="button" class="pbtn" data-asst-login>'+esc(t("Sign in with Claude"))+'</button>'+
      (ASST.login?'<p>'+esc(t("Finish signing in on the page that opened in your browser."))+'</p>':'')+'</div>';
  }else if(!ASST.msgs.length){
    body.innerHTML='<div class="asst-card"><h4>'+esc(t("Ask about your CV or your applications"))+'</h4>'+
      '<p>'+esc(t("Claude works through CV Studio's own tools. Every change it makes shows up for you to keep or undo."))+'</p>'+
      '<div class="asst-sugg">'+ASST_SUGGEST.map(s=>'<button type="button" data-asst-say="'+esc(s)+'">'+esc(t(s))+'</button>').join("")+'</div></div>';
  }else{
    body.innerHTML=ASST.msgs.map(asstMsg).join("")+
      (ASST.turn&&!ASST.msgs.some(m=>m.turn===ASST.turn&&m.role!=="you")?
        '<div class="asst-wait">'+esc(t("Claude is thinking…"))+'</div>':'');
    body.scrollTop=body.scrollHeight;
  }
  const plan=st.plan&&ASST_PLAN[st.plan];
  $("#asst-note").textContent=ready?(plan?t("Claude {plan} plan",{plan}):t("Your Claude plan")):"";
  $("#asst-stop").hidden=!ASST.turn;
  $("#asst-send").disabled=!!ASST.turn;
}

$("#asst-body").addEventListener("click",e=>{
  const b=e.target.closest("button"); if(!b) return;
  if(b.hasAttribute("data-asst-check")){ ASST.st=null; asstDraw(); asstStatus() }
  else if(b.hasAttribute("data-asst-login")) asstLogin();
  else if(b.dataset.asstSay) asstSend(t(b.dataset.asstSay));
});

/* Claude Code's own sign-in opens Anthropic's page in the browser; this
   asks again every two seconds, for three minutes, until it says yes. */
async function asstLogin(){
  try{ await post("/api/assistant/login",{}) }catch(e){ return toast(tx(e.message),true) }
  ASST.login=Date.now(); asstDraw();
  clearInterval(ASST.loginTimer);
  ASST.loginTimer=setInterval(async()=>{
    const st=await asstStatus();
    if((st&&st.signed_in)||Date.now()-ASST.login>180000){ clearInterval(ASST.loginTimer); ASST.login=null; asstDraw() }
  },2000);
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
    else if(ev.kind==="error"){ ASST.msgs.push({role:"error",text:ev.text,turn}); signedOut=signedOut||!!ev.signed_out }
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
