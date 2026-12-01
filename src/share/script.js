(()=>{const b=document.body.dataset,allDay=b.allday==="1";
const parse=v=>allDay?new Date(+v.slice(0,4),+v.slice(5,7)-1,+v.slice(8,10)):new Date(v);
const s=parse(b.start),e=parse(b.end),now=new Date();
const soon=document.getElementById("soon");
if(soon&&!document.querySelector(".note")){let t="";
if(now>=s&&now<e){t=allDay?"Today":"Happening now";soon.classList.add("live")}
else if(s>now){const rtf=new Intl.RelativeTimeFormat(undefined,{numeric:"auto"});
const day=d=>new Date(d.getFullYear(),d.getMonth(),d.getDate());
const days=Math.round((day(s)-day(now))/864e5),mins=Math.round((s-now)/6e4);
if(!allDay&&mins<60)t=rtf.format(mins,"minute");else if(!allDay&&mins<720)t=rtf.format(Math.round(mins/60),"hour");
else if(days<14)t=rtf.format(days,"day");else if(days<60)t=rtf.format(Math.round(days/7),"week");else t=rtf.format(Math.round(days/30.4),"month");
t=t[0].toUpperCase()+t.slice(1)}
if(t){soon.textContent=t;soon.hidden=false}}
const yours=document.getElementById("yours");
if(yours&&!allDay&&b.tz){const o={weekday:"short",day:"numeric",month:"short",hour:"numeric",minute:"2-digit"};
const here=new Intl.DateTimeFormat(undefined,o).format(s),there=new Intl.DateTimeFormat(undefined,{...o,timeZone:b.tz}).format(s);
if(here!==there){yours.textContent="Your time: "+here+" – "+new Intl.DateTimeFormat(undefined,{hour:"numeric",minute:"2-digit",timeZoneName:"short"}).format(e);yours.hidden=false}}})();