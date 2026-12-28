import type { Cell, Cite, Compare, Edge, Item, Saved, Slot, Version, World } from './types';

/* Contoso Enterprise: the sample workspace shown offline or with ?demo=1. */
type Row = {
  n: string; a: string; t: 'term' | 'metric'; s: 'ok' | 'rev'; m: string[]; p?: string; from?: string[]; inh?: string[]; lock?: number;
  d: string; one: string; syn: string[]; inc: string; exc: string; sent: (string | Slot)[]; rules: string[][]; live: [string, string];
};
const own = (v: string): Slot => ({ key: 'owner', label: 'Owner', options: ['Finance', 'Sales', 'Operations'], value: v, soft: true });
const sel = (key: string, label: string, options: string[]): Slot => ({ key, label, options, value: options[0] });
const chips = (key: string, label: string, all: string[], on: string[]): Slot => ({ key, label, chips: all, value: on });
const PEOPLE: Record<string, string> = { Finance: 'Priya Nair', Sales: 'Tom Becker', Operations: 'Mei Tanaka' };
const MODELS: Record<string, string> = { fin: 'Finance Reporting', sal: 'Sales Performance', ops: 'Operations Supply' };
const MODEL_AREA: Record<string, string> = { fin: 'Finance', sal: 'Sales', ops: 'Operations' };
const ROWS: Record<string, Row> = {
 cust:{n:'Customer',a:'Finance',t:'term',s:'ok',m:['fin','sal'],
  d:'A person or company that has bought from us and has an active account.',one:'Anyone with an active account, any size.',
  syn:['client','account','buyer'],inc:'Trade and retail accounts',exc:'Test accounts, closed accounts',
  sent:['is anyone with',sel('has','Qualifies with',['an active account','at least one order','a signed contract']),'in the last',sel('win','Time window',['12 months','24 months','6 months']),'. Owned by',own('Finance')],
  rules:[['Always','Test accounts never count as customers.'],['Usually','Count a group of companies once, at the parent.']],live:['8,417 customers','Active today, all regions']},
 ent:{n:'Enterprise Customer',a:'Finance',t:'term',s:'ok',m:['fin','sal'],p:'cust',from:['rev'],
  d:'A customer large enough to have a named account manager and its own pricing.',one:'Customers with annual revenue of at least A$100,000.',
  syn:['large customer','key account','strategic account'],inc:'Signed group contracts',exc:'Resellers, public sector panels',
  sent:['is a type of',sel('parent','Type of',['Customer','Supplier','Sales Region']),'where',sel('field','Rule is based on',['Annual revenue','Number of orders','Employees']),'is',sel('op','Comparison',['at least','more than','at most','less than']),{ key: 'val', label: 'Threshold', input: 'number', value: 'A$100,000' },'. Owned by',own('Finance')],
  rules:[['Always','Reviewed every quarter, never mid-quarter.']],live:['1,284 customers','Active today, all regions']},
 inv:{n:'Invoice',a:'Finance',t:'term',s:'ok',m:['fin'],
  d:'A bill sent to a customer for goods or services delivered.',one:'What we billed, by invoice date.',syn:['bill','tax invoice'],inc:'Credit notes',exc:'Draft and voided bills',
  sent:['counts once it is',sel('when','Counts when',['Sent','Approved','Paid']),'and is dated by',sel('date','Date used',['Invoice date','Due date','Payment date']),'. Owned by',own('Finance')],
  rules:[['Always','Bills between our own companies never count as sales.'],['Good to know','Credit notes carry the date of the original bill.']],live:['21,906 invoices','Q4 2026 to date, all regions']},
 net:{n:'Net Sales',a:'Finance',t:'metric',s:'ok',m:['fin'],inh:['inv'],
  d:'What we earned from sales after discounts and returns, before any costs.',one:'Excludes freight and internal returns. By invoice date.',
  syn:['net revenue','net turnover','NSV','net sales value','sales after returns','sales ex freight','invoiced sales','recognised sales','billed sales','top line','revenue after discounts'],inc:'Goods and services, after discounts',exc:'Freight, internal returns, customer returns, tax',
  sent:['adds up',sel('base','Adds up',['Invoice value','Order value','Payments received']),'by',sel('date','Date used',['Invoice date','Order date','Payment date']),', leaving out',chips('out','Leaves out',['Freight','Internal returns','Customer returns','Tax'],['Freight','Internal returns','Customer returns','Tax']),'. Owned by',own('Finance')],
  rules:[['Always','Freight is passed on at cost, so it is not sales.'],['Usually','Show in Australian dollars at month-end rates.']],live:['A$14.82M','Q4 2026 to date, all regions']},
 gm:{n:'Gross Margin %',a:'Finance',t:'metric',s:'rev',m:['fin'],from:['net'],
  d:'The share of net sales left after the direct cost of the goods.',one:'Formula changed on 23 Dec. Needs review.',syn:['GM%','margin','gross profit %'],inc:'Cost of goods sold',exc:'Overheads, salaries',
  sent:['is',sel('base','Starts from',['Net Sales (Finance)','Net Sales (Sales)']),'minus',sel('cost','Subtracts',['cost of goods sold','cost of goods and freight']),', as a share of net sales. Owned by',own('Finance')],
  rules:[['Always','Never add up margins. Work them out again from the totals.']],live:['38.4%','Q4 2026 to date, all regions']},
 gmx:{n:'Gross Margin % Excluding Intercompany Rebates',a:'Finance',t:'metric',s:'ok',lock:1,m:['fin'],from:['gm'],
  d:'Gross margin with rebates between our own companies taken out. Used in the board pack.',one:'The board version. Protected by Finance.',syn:['board margin','GM ex IC'],inc:'External rebates',exc:'Rebates between our own companies',
  sent:['is',sel('base','Starts from',['Gross Margin %']),'leaving out',chips('out','Leaves out',['Internal rebates'],['Internal rebates']),'. Owned by',own('Finance')],
  rules:[['Always','Used in the board pack. Finance must agree to any change.']],live:['36.9%','Q4 2026 to date, all regions']},
 rev:{n:'Annual Revenue',a:'Finance',t:'metric',s:'ok',m:['fin'],
  d:'Everything billed to one customer over the last 12 months.',one:'Per customer, last 12 months.',syn:['yearly revenue','12 month revenue'],inc:'All billed products and services',exc:'Tax',
  sent:['adds up',sel('base','Adds up',['Invoice value','Payments received']),'over the last',sel('win','Time window',['12 months','4 quarters','24 months']),'. Owned by',own('Finance')],
  rules:[['Usually','Use the group total when a customer has several accounts.']],live:['A$57.90M','Last 12 months, all regions']},
 ord:{n:'Order',a:'Sales',t:'term',s:'ok',m:['sal'],
  d:'A confirmed request to buy, before anything is shipped or billed.',one:'Confirmed requests to buy.',syn:['sales order','booking','purchase'],inc:'Online, phone and field orders',exc:'Quotes, test orders',
  sent:['counts once it is',sel('when','Counts when',['Confirmed','Placed','Shipped']),', leaving out',chips('out','Leaves out',['Cancelled orders','Test orders'],['Test orders']),'. Owned by',own('Sales')],
  rules:[['Always','One order counts once, even if it ships in parts.'],['Good to know','Phone orders appear the next morning.']],live:['24,310 orders','Q4 2026 to date, all regions']},
 onl:{n:'Online Order',a:'Sales',t:'term',s:'ok',m:['sal'],p:'ord',
  d:'An order the customer placed on our website or app.',one:'Orders placed on the website or app.',syn:['web order','ecommerce order'],inc:'Website and app',exc:'Orders keyed in by staff',
  sent:['is a type of',sel('parent','Type of',['Order','Invoice']),'where',sel('field','Rule is based on',['Channel','Device']),'is',sel('val','Value',['Website or app','Website only','App only']),'. Owned by',own('Sales')],
  rules:[],live:['9,672 orders','Q4 2026 to date, all regions']},
 nets:{n:'Net Sales',a:'Sales',t:'metric',s:'rev',m:['sal'],inh:['ord'],
  d:'The value of confirmed orders after discounts, with freight kept in.',one:'Includes freight. By order date.',syn:['sales','booked sales','sales value'],inc:'Goods, services and freight, after discounts',exc:'Customer returns, tax',
  sent:['adds up',sel('base','Adds up',['Order value','Invoice value']),'by',sel('date','Date used',['Order date','Invoice date']),', leaving out',chips('out','Leaves out',['Freight','Customer returns','Tax'],['Customer returns','Tax']),'. Owned by',own('Sales')],
  rules:[['Usually','Freight counts, because the customer sees one price.']],live:['A$15.44M','Q4 2026 to date, all regions']},
 aov:{n:'Average Order Value',a:'Sales',t:'metric',s:'ok',m:['sal'],
  d:'What a typical order is worth.',one:'Order value divided by number of orders.',syn:['AOV','basket size','order size'],inc:'All confirmed orders',exc:'Test orders',
  sent:['is',sel('base','Starts from',['Order value','Invoice value']),'divided by',sel('by','Divided by',['Number of orders','Number of customers']),'. Owned by',own('Sales')],
  rules:[['Always','Never add up averages across regions.']],live:['A$635','Q4 2026 to date, all regions']},
 pipe:{n:'Sales Pipeline',a:'Sales',t:'metric',s:'rev',m:['sal'],
  d:'The value of deals that are open and not yet won or lost.',one:'Open deals only. No owner sign-off yet.',syn:['open deals','funnel','forecast'],inc:'Open deals',exc:'Won and lost deals',
  sent:['adds up open deals from',sel('stage','Starts at stage',['Qualified','First contact','Proposal']),'onwards. Owned by',own('Sales')],
  rules:[['Usually','Weight each deal by its stage.']],live:['A$31.70M','Open today, all regions']},
 reg:{n:'Sales Region',a:'Sales',t:'term',s:'ok',m:['sal'],
  d:'The territory a customer is served from.',one:'Territory that serves the customer.',syn:['territory','patch','area'],inc:'All Australian and New Zealand territories',exc:'Partner territories',
  sent:['is set by the customer\u2019s',sel('by','Set by',['Billing address','Delivery address','Account manager']),'. Owned by',own('Sales')],
  rules:[['Good to know','Tasmania reports under Victoria.']],live:['9 regions','Active today']},
 prod:{n:'Product',a:'Operations',t:'term',s:'ok',m:['ops','sal'],
  d:'Something we stock and sell under its own code.',one:'Anything we stock and sell.',syn:['item','SKU','article'],inc:'Bundles, spare parts',exc:'Services, gift cards',
  sent:['is anything with',sel('has','Qualifies with',['a stock code','a price','a supplier']),'that is',sel('st','Status',['Active','Active or retired']),'. Owned by',own('Operations')],
  rules:[['Always','A bundle counts as one product.']],live:['3,562 products','Active today']},
 sup:{n:'Supplier',a:'Operations',t:'term',s:'ok',m:['ops'],
  d:'A company we buy products from.',one:'Companies we buy from.',syn:['vendor','manufacturer'],inc:'Local and overseas suppliers',exc:'Freight companies',
  sent:['is any company with',sel('has','Qualifies with',['an open contract','a purchase in 12 months']),'. Owned by',own('Operations')],
  rules:[],live:['214 suppliers','Active today']},
 shp:{n:'Shipment',a:'Operations',t:'term',s:'ok',m:['ops'],
  d:'One delivery leaving a warehouse for a customer.',one:'One delivery to a customer.',syn:['delivery','consignment'],inc:'Part deliveries',exc:'Moves between warehouses',
  sent:['counts once it is',sel('when','Counts when',['Dispatched','Packed','Delivered']),'. Owned by',own('Operations')],
  rules:[['Good to know','One order can have several shipments.']],live:['26,118 shipments','Q4 2026 to date']},
 wh:{n:'Warehouse',a:'Operations',t:'term',s:'ok',m:['ops'],
  d:'A site where we hold stock.',one:'Sites that hold our stock.',syn:['DC','depot','distribution centre'],inc:'Own and shared sites',exc:'Shops',
  sent:['is any site that',sel('has','Qualifies when it',['holds stock','ships orders']),'. Owned by',own('Operations')],
  rules:[],live:['11 warehouses','Active today']},
 otd:{n:'On-Time Delivery %',a:'Operations',t:'metric',s:'ok',m:['ops'],
  d:'The share of shipments that arrived by the promised date.',one:'Arrived by the promised date.',syn:['OTD','DIFOT','delivery performance'],inc:'Part deliveries',exc:'Customer pick-ups',
  sent:['counts shipments that arrived within',sel('grace','Grace period',['0 days','1 day','2 days']),'of the',sel('date','Date used',['Promised date','Requested date']),'. Owned by',own('Operations')],
  rules:[['Always','A late part delivery makes the whole order late.']],live:['93.1%','Q4 2026 to date']},
 stk:{n:'Days of Stock on Hand',a:'Operations',t:'metric',s:'ok',m:['ops'],
  d:'How long current stock would last at the present rate of sale.',one:'Stock divided by average daily sales.',syn:['stock cover','inventory days','DOH'],inc:'Sellable stock',exc:'Damaged stock',
  sent:['divides sellable stock by average daily sales over',sel('win','Time window',['90 days','30 days','12 months']),'. Owned by',own('Operations')],
  rules:[],live:['41 days','As of this morning']},
};
/* from, verb, read backwards, to, f = can filter / d = describes */
const LINKS: [string, string, string, string, string][] = [
 ['cust','places','is placed by','ord','f'],['cust','is billed by','bills','inv','f'],['cust','is measured by','measures','net','f'],['cust','belongs to','covers','reg','f'],
 ['cust','is measured by','measures','nets','f'],['cust','is measured by','measures','gm','f'],['cust','is measured by','measures','gmx','f'],['cust','receives','is sent to','shp','d'],
 ['ord','includes','is included in','prod','d'],['ord','becomes','starts as','inv','f'],['ord','ships as','fulfils','shp','d'],['ord','is measured by','measures','nets','f'],['ord','is measured by','measures','aov','f'],
 ['prod','is supplied by','supplies','sup','f'],['prod','is stored in','stores','wh','f'],['prod','is measured by','measures','stk','f'],['prod','is measured by','measures','gm','d'],
 ['sup','delivers to','receives from','wh','d'],['shp','leaves from','sends out','wh','f'],['shp','is measured by','measures','otd','f'],['wh','is measured by','measures','stk','f'],
 ['net','adds up','is added into','inv','f'],['net','same name as','same name as','nets','d'],['net','feeds','uses','gm','f'],['gm','feeds','uses','gmx','f'],['rev','adds up','is added into','inv','f'],['rev','decides','is decided by','ent','f'],
 ['reg','is measured by','measures','pipe','f'],['reg','is measured by','measures','nets','f'],
 ['cust','has a type','is a type of','ent','f'],['ord','has a type','is a type of','onl','f'],
];
/* what each item is worked out from: drives Ripple */
const DEPS: Record<string, string[]> = {ent:['cust','rev'],rev:['inv'],net:['inv','ent'],gm:['net','prod'],gmx:['gm'],nets:['ord','ent'],aov:['ord'],onl:['ord'],pipe:['reg'],shp:['ord','wh'],otd:['shp'],stk:['prod','wh']};

const NOTES: Record<string, string> = {
  gm: 'The formula now takes off inbound freight as well, so margin will read lower than last quarter.',
  nets: 'Close to the Finance version, but freight stays in and the date is when the order was placed.',
  pipe: 'Counts open deals from Qualified onwards. An owner still needs to agree the starting stage.',
};

/** "Counted by #invoice date#" becomes plain text plus an underlined phrase. */
const cell = (t: string): Cell => t.split('#').map((x, i) => (i % 2 ? { phrase: x } : x)).filter((x) => x !== '');
const rows = (r: string[][]): Compare['rows'] => r.map(([k, a, b]) => [k, cell(a), cell(b)]);
const cite = (quote: string, tag: string, source: string, via?: string): Cite[] => [{ quote, tag, source, via }];

const COMPARES: Compare[] = [
  {
    key: 'net', kind: 'duplicate', short: 'Net Sales', title: 'Two teams use the name Net Sales for different things',
    sub: 'Both appear in reports this quarter. Pick what should happen next.', a: 'Finance', b: 'Sales', left: 'net', right: 'nets', winners: ['left'],
    headBadges: ['ok', 'rev'], statusRow: ['Certified on 2 Oct 2026', 'Never certified'], newName: 'Net Sales Including Freight',
    ai: 'Finance leaves out freight and internal returns and counts on invoice date. Sales keeps freight in and counts on order date.',
    rows: rows([
      ['Meaning', 'Sales after discounts and returns', 'Confirmed orders after discounts'],
      ['Unit', 'Australian dollars', 'Australian dollars'],
      ['Period', 'Counted by #invoice date#', 'Counted by #order date#'],
      ['Includes', 'Goods and services', 'Goods, services and #freight#'],
      ['Excludes', '#Freight# and #internal returns#, customer returns, tax', 'Customer returns, tax'],
      ['Source model', 'Finance Reporting', 'Sales Performance'],
    ]),
    cites: {
      a2: [cite('A sale counts on the day the bill is dated.', 'Always', 'Finance rule 2, confirmed by Priya Nair, 2 Oct 2026')],
      b2: [cite('A sale counts on the day the order is confirmed.', 'Always', 'Sales rule 1, confirmed by Tom Becker, 18 Aug 2026', 'From Order')],
      b3: [cite('Freight counts, because the customer sees one price.', 'Usually', 'Sales rule 3, set by Tom Becker, 18 Aug 2026')],
      a4: [
        cite('Freight is passed on at cost, so it is not sales.', 'Always', 'Finance rule 4, confirmed by Priya Nair, 2 Oct 2026'),
        cite('Bills between our own companies never count as sales.', 'Always', 'Invoice rule 1, confirmed by Priya Nair, 2 Oct 2026', 'From Invoice'),
      ],
    },
    choices: {
      same: { title: 'Net Sales (Sales) becomes another name for Net Sales (Finance)', detail: 'One definition, two names. Reports from both teams keep working.', risk: 16, hits: ['net', 'nets'], done: 'Net Sales is now one metric with two names.' },
      rename: { title: 'Rename the Sales version', detail: '', risk: 6, hits: ['nets'], done: 'Both versions stay, and the Sales one gets a new name.' },
      left: { title: 'Net Sales (Finance) becomes the official Net Sales', detail: 'The Sales version stays visible, marked "Use Finance version".', risk: 12, hits: ['net', 'nets'], done: 'Finance is the official Net Sales.' },
    },
  },
  {
    key: 'gm', kind: 'drift', short: 'Gross Margin %', title: 'Gross Margin % changed since it was certified',
    sub: 'The formula in Finance Reporting changed on 23 Dec 2026. Nobody has confirmed it yet.', a: 'Certified 20 Nov', b: 'In the model now', left: 'gm', right: 'gm', winners: [],
    headBadges: [null, 'rev'], statusRow: ['Certified on 20 Nov 2026', 'Not confirmed'], newName: '',
    ai: 'The new formula also takes off inbound freight. Margin will read lower than in the last board pack.',
    rows: rows([
      ['Meaning', 'Share of net sales left after direct costs', 'Share of net sales left after direct costs'],
      ['Unit', 'Percent', 'Percent'],
      ['Period', 'Invoice date', 'Invoice date'],
      ['Subtracts', '#Cost of goods sold#', '#Cost of goods sold and inbound freight#'],
      ['Excludes', 'Overheads, salaries', 'Overheads, salaries'],
      ['Source model', 'Finance Reporting', 'Finance Reporting'],
    ]),
    cites: {
      a3: [cite('Margin takes off the cost of the goods and nothing else.', 'Always', 'Finance rule 7, confirmed by Priya Nair, 20 Nov 2026')],
      b3: [cite('No signed-off rule covers inbound freight yet.', 'Needs review', 'Formula changed in Finance Reporting, 23 Dec 2026')],
    },
    choices: {
      confirm: { title: 'Gross Margin %: new definition confirmed', detail: 'Cost of goods now includes inbound freight. Certified again.', risk: 10, hits: ['gm', 'gmx'], done: 'New Gross Margin % definition confirmed.' },
      keep: { title: 'Gross Margin %: keep the version certified on 20 Nov', detail: 'The model owner is asked to change the formula back.', risk: 8, hits: ['gm', 'gmx'], done: 'Gross Margin % keeps the version certified on 20 Nov.' },
    },
    drift: {
      text: 'The formula in Finance Reporting is not the one certified on 20 Nov.', certified: 'Net sales minus cost of goods sold', now: 'Net sales minus cost of goods sold ', added: 'and inbound freight',
      ai: 'Margin will read lower. The protected board margin uses this too.', plain: '1 part of the formula differs. 1 protected metric uses it.',
    },
  },
];

const saved = (pub: Saved['pub'] = {}): Saved => ({ pub, dec: {}, words: [] });
const VERSIONS: Version[] = [
  { name: 'q4-close', date: '22 Dec 2026, 5:40 pm', who: 'Priya Nair', note: 'Signed-off numbers for quarter close.', current: true, saved: saved(), undo: [] },
  { name: 'fy27-budget', date: '30 Nov 2026, 9:15 am', who: 'Tom Becker', note: 'Definitions used to set the FY27 budget.', current: false, saved: saved({ ord: { when: 'Placed' }, stk: { win: '30 days' } }), undo: ['Order counts when Placed, not Confirmed', 'Days of Stock on Hand uses 30 days, not 90'] },
  { name: 'initial-draft', date: '14 Sep 2026, 2:05 pm', who: 'Mei Tanaka', note: 'First version built from the 3 models.', current: false, saved: saved({ ent: { val: 'A$50,000' }, rev: { base: 'Payments received' } }), undo: ['Enterprise Customer starts at A$50,000, not A$100,000', 'Annual Revenue adds up payments received, not invoice value'] },
];

/** Changes colleagues already proposed in the sample workspace. */
export const TEAM = [
  { id: 'b1', title: 'Supplier: add "trade partner" as another name', detail: 'Search will find Supplier by either name. No figures move.', by: 'Mei Tanaka', risk: 4, hits: [] as string[], syn: ['sup', 'trade partner'] },
  { id: 'b2', title: 'Average Order Value: leaves out cancelled orders', detail: 'Leaves out: Test orders -> Test orders and cancelled orders.', by: 'Tom Becker', risk: 14, hits: ['aov'], excludes: ['aov', ', cancelled orders'] },
];

export const DEMO_PAIR = {
  left: 'A$14.82M', leftSub: 'Finance Reporting', right: 'A$15.44M', rightSub: 'Sales Performance', lead: 'Sales reads A$0.62M higher.',
  note: 'The wording shows how the two differ, not how much each difference is worth. Run a reconciliation check for the exact split.',
};

export function demoWorld(): World {
  const items: Record<string, Item> = {};
  const place = (id: string, type: 'model' | 'area', name: string, area: string): Item => ({
    id, type, name, area, status: 'ok', models: [], desc: '', short: '', syn: [], who: '', keeper: PEOPLE[area], rules: [], ioTitle: '', io: [],
  });
  for (const [id, r] of Object.entries(ROWS))
    items[id] = {
      id, name: r.n, type: r.t, area: r.a, status: r.s, models: r.m, desc: r.d, short: r.one, syn: r.syn, sentence: r.sent, sample: r.live,
      who: `${r.a}, looked after by ${PEOPLE[r.a]}`, keeper: PEOPLE[r.a], rules: r.rules.map(([when, text]) => ({ when, text })), ownRules: r.rules.length, ioTitle: 'What counts',
      io: [['Includes', r.inc], ['Excludes', r.exc]], parent: r.p, from: r.from, ruleParents: r.inh, locked: !!r.lock, note: NOTES[id],
    };
  for (const [k, name] of Object.entries(MODELS)) {
    items['m_' + k] = place('m_' + k, 'model', name, MODEL_AREA[k]);
    items['m_' + k].desc = 'Last refreshed 28 Dec 2026, 6:00 am.';
  }
  for (const a of Object.keys(PEOPLE)) {
    items['a_' + a] = place('a_' + a, 'area', a, a);
    items['a_' + a].desc = `Terms and metrics looked after by ${PEOPLE[a]} and the ${a} team.`;
  }
  const edges: Edge[] = LINKS.map(([a, verb, back, z, k]) => ({ a, verb, back, z, filters: k === 'f' }));
  return {
    live: false, etag: 'sample', title: 'Contoso Enterprise', items, edges, deps: DEPS, areas: Object.keys(PEOPLE), compares: COMPARES,
    requests: [{ word: 'takings', count: 7, to: 'net', suggested: true, ai: '"Takings" is an everyday word for money from sales. Finance holds the certified version.', plain: 'Net Sales (Finance) is the only certified sales metric.' }],
    versions: structuredClone(VERSIONS), startAt: 'ent', startPath: ['cust', 'prod'], modelName: MODELS, aiReady: true, sourcePath: 'Files/ontology/v1/', tools: [],
    setup: {
      Claude: 'claude mcp add open-fabric-ontology -- open-fabric-ontology --workspace "Finance Prod"',
      'Copilot Studio': 'https://ontology.contoso.example/mcp',
      Cursor: '{"open-fabric-ontology":{"command":"open-fabric-ontology","args":["--workspace","Finance Prod"]}}',
    },
  };
}
