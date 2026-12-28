/* Clicks through the sample workspace at one screen size. The map walk and the edit to publish flow are separate runs. */
import { CHROME, F, chromium, tally } from './lib.mjs';
const [w,h]=process.argv[2].split('x').map(Number),O=process.env.QA_SHOTS;
const part=process.argv[3]??'map',half=process.argv[4];
const {ok,done}=tally(`sample ${part}${half?` ${half} of 2`:''} ${w}x${h}`);
const BAN=/\b(RDF|OWL|triples?|YAML|DAG|AST|namespace|canonical|nodes?|edges?)\b/i;
const b=await chromium.launch({executablePath:CHROME});
{
 const c=await b.newContext({viewport:{width:w,height:h},reducedMotion:'reduce'}),p=await c.newPage(),errs=[],net=[];
 p.on('pageerror',e=>errs.push(e.message));p.on('console',m=>m.type()==='error'&&errs.push(m.text()));p.on('request',r=>r.url()!==F&&net.push(r.url()));
 await p.goto(F);await p.waitForTimeout(700);
 const tag=`${w}x${h}`,T=s=>p.locator(s).innerText(),shot=n=>O&&p.screenshot({path:`${O}/${n}-${tag}.png`});
 const tab=n=>p.click(`#tabs button:has-text("${n}")`);
 const chk=async(m,{business=true}={})=>{await p.waitForTimeout(90);
  const r=await p.evaluate(()=>{const out={clip:[],svg:[],ov:[]},W=innerWidth,d=document.documentElement;
   out.hx=d.scrollWidth-W;out.vy=d.scrollHeight-innerHeight;
   const vis=e=>{const r=e.getBoundingClientRect();return r.width&&r.height&&getComputedStyle(e).visibility!=='hidden'};
   for(const e of document.querySelectorAll('button,select,input,.bdg,h1,h2,h3,.view,.panel .scr,.rail,.tree,.bar,.card')){if(!vis(e))continue;const r=e.getBoundingClientRect();
    if(r.right>W+.5||r.left<-.5||(e.matches('button,.bdg,h2,.panel .scr,.rail,.tree,.bar,.card')&&e.scrollWidth>e.clientWidth+1&&getComputedStyle(e).display!=='inline'))out.clip.push(e.tagName+'.'+e.className+':'+e.innerText.slice(0,40))}
   const cv=document.querySelector('#canvas');if(cv&&vis(cv)){const C=cv.getBoundingClientRect(),bx=[...document.querySelectorAll('#boxes>g')].map(g=>({n:g.getAttribute('aria-label'),r:g.querySelector('rect').getBoundingClientRect(),g}));
    const lg=document.querySelector('#legend').getBoundingClientRect();
    for(const a of bx){if(a.r.left<C.left||a.r.right>C.right||a.r.top<C.top||a.r.bottom>C.bottom)out.svg.push('outside '+a.n);
     if(a.r.bottom>lg.top&&a.r.left<lg.right&&lg.width)out.svg.push('legend hit '+a.n);
     for(const t of a.g.querySelectorAll('text')){const q=t.getBoundingClientRect();if(q.right>a.r.right-2||q.bottom>a.r.bottom+1)out.svg.push('text spill '+a.n)}
     for(const z of bx)if(z!==a&&a.r.left<z.r.right&&z.r.left<a.r.right&&a.r.top<z.r.bottom&&z.r.top<a.r.bottom)out.svg.push('overlap '+a.n+'/'+z.n)}
    for(const t of document.querySelectorAll('#links text')){const q=t.getBoundingClientRect();for(const a of bx)if(q.left<a.r.right-1&&a.r.left+1<q.right&&q.top<a.r.bottom-1&&a.r.top+1<q.bottom)out.svg.push(`verb "${t.textContent}" hits ${a.n}`)}}
   out.text=document.body.innerText+' '+[...document.querySelectorAll('[placeholder],[title],[aria-label]')].map(e=>[e.placeholder,e.title,e.getAttribute('aria-label')].join(' ')).join(' ');return out});
  ok(r.hx<=0,`${tag} ${m} horizontal overflow`,r.hx);ok(r.vy<=0,`${tag} ${m} page vertical overflow`,r.vy);
  ok(!r.clip.length,`${tag} ${m} clipped`,r.clip);ok(!r.svg.length,`${tag} ${m} map`,[...new Set(r.svg)]);
  if(business)ok(!BAN.test(r.text),`${tag} ${m} jargon`,r.text.match(BAN));
  ok(!/[\u2013\u2014]/.test(r.text),`${tag} ${m} dash`);ok(!/az[u]re|found[r]y/i.test(r.text),`${tag} ${m} AI vendor`)};
 const open=async i=>{if(i.startsWith('m_')){await p.click(`#rail [data-v=${{m_fin:'inv',m_sal:'ord',m_ops:'sup'}[i]}]`);await p.click(`#boxes g[data-v=${i}]`)}else await p.click(`#rail [data-act=go][data-v=${i}]`)};
 /* every metric and model counted in the headline is also amber on the map */
 const drawn=async i=>{if(i[1]==='_')return;const m=/Affects (\d+) .* in (\d+) model/.exec(await T('#rip')),n=[+(m?.[1]??0),+(m?.[2]??0)],got=[await p.locator('#boxes .amb.metric').count(),await p.locator('#boxes .amb.model').count()];ok(String(n)===String(got),`${tag} counted but not drawn ${i}`,[n,got])};
 if(part==='map'){
 await chk('map');await shot('1-map');
 ok((await T('#tabs')).replace(/\s+/g,' ').includes('To decide (3)')&&(await T('#tabs')).includes('Publish (2)'),tag+' badges');
 const ids=await p.$$eval('#rail [data-act=go]',e=>[...new Set(e.map(x=>x.dataset.v))]);ok(ids.length===19,tag+' every item in the tree',ids.length);
 for(const i of [...ids,'m_fin','m_sal','m_ops'].filter((_,n)=>!half||n%2===half-1)){await open(i);await chk('item '+i);
   if(await p.locator('#boxes .more').count()){await p.click('#boxes .more');await chk('expanded '+i)}
   const pv=p.locator('#bar button:has-text("Preview")');if(await pv.count()){await pv.click();await chk('preview '+i);await drawn(i);if(i==='net'&&w!==1440)await shot('x-preview-net');await pv.click()}
   await p.click('#bar button:has-text("Read backwards")');await chk('backwards '+i);await p.click('#bar button:has-text("Read backwards")')}
 await p.click('#rail [data-v=ent]');await p.click('#boxes g[aria-label^="Order,"]');ok((await T('#panel h2'))==='Order',tag+' recentre');await p.waitForTimeout(400);await shot('x-order');
 await p.click('#bar button:has-text("Follow")');await chk('path');ok((await T('#pathline'))==='Customer -> places -> Order -> includes -> Product',tag+' path',await T('#pathline'));await shot('x-path');
 await p.click('#bar button:has-text("Read backwards")');await chk('path back');await p.click('#bar button:has-text("Read backwards")');
 for(const [a,z] of [['reg','sup'],['inv','wh'],['ent','sup'],['onl','reg']]){await p.selectOption('#pa',a);await p.selectOption('#pb',z);await chk(`path ${a}-${z}`);if(a==='ent')await shot('x-path-long');ok((await T('#pathline')).includes('->'),`path exists ${a} ${z}`)}
 await p.click('#rib button:has-text("Close path")');
 }else{
 await p.click('#rail [data-v=ent]');ok((await T('#live')).includes('0 live queries on open'),tag+' unqueried');await p.click('#live button');await p.waitForTimeout(900);ok(/1,284 customers[\s\S]*Checked \d/.test(await T('#live')),tag+' live');
 await p.fill('#sent input','250000');await chk('ripple');
 ok((await T('#rip'))==='What will change: Affects 4 official metrics in 2 models. 1 is protected.',tag+' ripple count',await T('#rip'));
 ok((await p.locator('#boxes .amb.metric').count())===4,tag+' amber boxes');ok((await T('#tabs')).includes('Publish (3)'),tag+' draft queued');ok((await T('#brief')).includes('Suggested'),tag+' AI brief');await shot('2-ripple');
 await p.click('#ai');ok(!(await T('body')).includes('Suggested'),tag+' AI off map');ok((await T('#brief')).startsWith('Changed:'),tag+' template');await chk('ripple AI off');await shot('x-ripple-ai-off');await p.click('#ai');
 await p.click('#rib button:has-text("Reset")');ok((await T('#tabs')).includes('Publish (2)')&&!(await p.locator('#rip').count()),tag+' reset');
 await p.selectOption('#sent [data-slot=owner]','Sales');ok((await T('#rip')).includes('No official figures move'),tag+' owner edit');await p.click('#sent button:has-text("Reset")');
 await p.click('#rail [data-v=net]');await p.click('#sent .chip:has-text("Freight")');await chk('net edit');await shot('x-net-edit');ok((await T('#rip')).includes('Affects'),tag+' chip ripple');await p.click('#sent button:has-text("Reset")');
 await p.click('#rail [data-v=ent]');await p.fill('#sent input','');ok((await T('#tabs')).includes('Publish (2)'),tag+' empty not queued');await p.fill('#sent input','250000');
 // describe a change, all in the page
 const say=async t=>{await p.fill('#say input',t);await p.keyboard.press('Enter');await p.waitForTimeout(60)};
 await p.click('#sent button:has-text("Reset")');await p.fill('#say input','Customer');ok((await T('#tabs')).includes('Publish (2)'),tag+' typing drafts nothing');
 await say('Enterprise Customer is a type of Customer where Annual revenue is at least A$250,000. Exclude test accounts. Paint it green.');
 ok((await p.inputValue('#sent [data-slot=val]'))==='A$250,000'&&(await T('#rip')).includes('Affects 4 official metrics')&&(await T('#tabs')).includes('Publish (3)'),tag+' described draft',await T('#rip'));
 ok((await T('#said')).includes('Drafted from your wording')&&(await T('#said')).includes('Not used: Paint it green'),tag+' said',await T('#said'));ok((await T('#panel .rules')).includes('Exclude test accounts.'),tag+' drafted rule');await chk('described');await shot('p2-describe');
 await say('Number of orders is over 1.5k');ok((await p.inputValue('#sent [data-slot=val]'))==='1,500'&&(await p.inputValue('#sent [data-slot=op]'))==='more than'&&(await p.inputValue('#sent [data-slot=field]'))==='Number of orders',tag+' other field');
 await p.click('#dft button');ok((await T('#tabs')).includes('Publish (2)')&&!(await T('#said')).trim(),tag+' described reset');await say('Paint it green');ok((await T('#said')).includes('Nothing here could be drafted')&&(await T('#tabs')).includes('Publish (2)'),tag+' nothing guessed');await chk('not drafted');
 await p.click('#rail [data-v=net]');await say('Keep freight. Owned by Sales.');ok((await p.getAttribute('.chip:has-text("Freight")','aria-pressed'))==='false'&&(await p.inputValue('#sent [data-slot=owner]'))==='Sales',tag+' chips and owner');await p.click('#dft button');await p.click('#rail [data-v=gmx]');ok(!(await p.locator('#say').count()),tag+' protected has no helper');
 await p.click('#rail [data-v=ent]');await p.fill('#sent input >> nth=0','250000');
 // search + mcp
 await p.fill('#q','takings');ok((await T('#drop')).includes("No match yet for 'takings'"),tag+' takings none');await p.waitForTimeout(400);ok((await T('#related')).includes('Net Sales (Finance)'),tag+' related meaning');await shot('x-search-none');await p.click('#drop button:has-text("Ask for this")');ok((await T('#drop')).includes('You asked for this'),tag+' ask');await chk('search none');
 await p.fill('#q','net');await chk('search net');await shot('x-search-net');await p.keyboard.press('Escape');
 await p.click('#mcpb');await chk('mcp');ok((await p.locator('#pop dt').count())===7,tag+' 7 tools');await shot('x-mcp');await p.keyboard.press('Escape');
 // decide
 await tab('To decide');await chk('decide');await shot('3-decide');await p.click('.ph:has-text("internal returns")');ok((await T('.cite')).includes('From Invoice'),tag+' citation');await shot('x-cite');
 for(const x of await p.$$eval('.ph',e=>e.map(q=>q.dataset.v))){if((await p.getAttribute(`.ph[data-v="${x}"]`,'aria-expanded'))!=='true')await p.click(`.ph[data-v="${x}"]`);ok(await p.locator('.cite').count()===1,tag+' cite '+x)}
 await p.click(`.ph[aria-expanded=true]`);
 await p.click('[data-act=fig]');await p.waitForTimeout(1000);ok(/14\.82M[\s\S]*15\.44M/.test(await T('#figs')),tag+' figs');await chk('compare live');await shot('4-decide-live');
 await p.click('#ai');ok(!(await T('#v-decide')).includes('Suggested')&&(await T('#why')).includes('5 of 6 fields differ'),tag+' decide AI off',await T('#why'));await chk('decide off');await p.click('#ai');
 await p.click('#drift button:has-text("Review")');await chk('review');await shot('x-review');await p.click('#drift button:has-text("Cancel")');
 await p.click('#drift button:has-text("Open in Compare")');await chk('gm compare');await shot('x-gm');await p.click('button:has-text("Back to Net Sales")');
 for(const v of ['Same thing','Keep both, rename one','Make Finance official','Not now']){await p.click(`.cmp .foot button:has-text("${v}")`);ok((await T('#tabs')).includes('To decide (2)'),tag+' dec '+v);ok((await T('#tabs')).includes(v==='Not now'?'Publish (3)':'Publish (4)'),tag+' pub '+v);await chk('after '+v);if(v.startsWith('Keep'))await shot('x-rename');await p.click('#undo button');ok((await T('#tabs')).includes('To decide (3)')&&(await T('#tabs')).includes('Publish (3)'),tag+' undo '+v)}
 await p.click('.req button:has-text("Add synonym")');ok((await T('#tabs')).includes('To decide (2)'),tag+' syn');await p.fill('#q','takings');ok((await T('#drop')).includes('Net Sales (Finance)'),tag+' takings resolves');await chk('search takings');await shot('x-search-found');await p.keyboard.press('Escape');
 await p.click('.cmp .foot button:has-text("Make Finance official")');await p.click('#drift button:has-text("Review")');await p.click('#drift button:has-text("Confirm")');ok((await T('#tabs')).includes('To decide (0)'),tag+' zero');await chk('all decided');await shot('x-decided');
 // publish
 await tab('Publish');await chk('publish full');await shot('x-publish-full');
 const p2=await c.newPage();await p2.goto(F);await p2.click('#tabs button:has-text("Publish")');await p2.waitForTimeout(300);ok((await p2.locator('.sum').innerText()).includes('18 / 100'),tag+' risk 18');O&&await p2.screenshot({path:`${O}/5-publish-${tag}.png`});await p2.click('[data-act=tech]');await p2.waitForTimeout(200);O&&await p2.screenshot({path:`${O}/6-publish-technical-${tag}.png`});
 await p2.close();
 await p.click('[data-act=tech]');const h1=await T('.tech dd >> nth=0');await chk('tech',{business:false});
 const n=await p.locator('[data-tick]').count(),un=await p.locator('[data-tick]:not(:checked)').count();ok(un>0,tag+' metrics unticked');
 for(let i=0;i<n;i++)await p.locator('[data-tick]').nth(i).check();ok(h1!==await T('.tech dd >> nth=0'),tag+' receipt follows');
 ok((await p.inputValue('#cko'))==='',tag+' note empty until accepted');await p.click('[data-act=note]');ok((await p.inputValue('#cko')).length>5,tag+' note');
 await p.fill('#cko','Ask priya@contoso.com or 0412 345 678. Threshold is A$250,000 from 2026.');await p.waitForTimeout(500);ok((await T('#pii')).includes('2 personal details found'),tag+' personal details',await T('#pii'));await chk('personal details',{business:false});await shot('p2-personal');await p.fill('#cko','Signed off for the board.');await p.waitForTimeout(500);ok((await T('#pii')).includes('No personal details found'),tag+' clean',await T('#pii'));await chk('clean',{business:false});await shot('p2-clean');
 await p.click('#pubb');await p.waitForTimeout(300);ok((await T('#tabs')).includes('Publish (0)'),tag+' published');ok((await T('.hist li >> nth=0')).includes('q4-board-pack'),tag+' timeline');ok((await T('#toast')).includes('Published'),tag+' toast');await p.click('[data-act=tech]');await chk('published');await shot('7-published');
 await p.click('.hist li:has-text("q4-close") >> button:has-text("Restore") >> nth=0');await chk('restore');await shot('x-restore');await p.click('button:has-text("Go back to this version")');ok((await T('.hist li >> nth=0')).includes('q4-close-restored'),tag+' restored');ok((await T('#tabs')).includes('To decide (3)'),tag+' decisions return');
 await tab('Map');ok((await p.inputValue('#sent input'))==='A$100,000',tag+' old value back');await p.fill('#q','takings');ok((await T('#drop')).includes('No match yet'),tag+' word undone');await p.keyboard.press('Escape');await tab('Publish');
 await p.click('.hist li:has-text("q4-board-pack") >> button:has-text("Restore") >> nth=0');await p.click('button:has-text("Go back to this version")');
 await tab('Map');ok((await p.inputValue('#sent input'))==='A$250,000',tag+' published value is live',await p.inputValue('#sent input'));
 }
 ok(!errs.length,tag+' console',errs);ok(!net.length,tag+' network',net);await c.close();
}
await b.close();done();
