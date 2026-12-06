import React, {useState} from 'react';
import Link from '@docusaurus/Link';
import useBrokenLinks from '@docusaurus/useBrokenLinks';

const scenes = [
  {id:'edit', label:'Code intelligence', title:'Stay in your flow.', description:'A proposed editing experience with semantic completion, precise navigation and refactoring built around the language you are working in.', link:'/docs/architecture', filename:'workspace.rs', lines:[
    ['comment','// Illustrative workspace API'],
    ['keyword','use core::workspace::Workspace;'],
    ['',''],
    ['keyword','async fn open_project(path: &Path) -> Result<()> {'],
    ['','    let workspace = Workspace::open(path).await?;'],
    ['','    let profile = workspace.language_profile();'],
    ['','    profile.activate_on_demand().await?;'],
    ['','    Ok(())'],
    ['keyword','}']
  ], panel:'COMPLETION CONCEPT', detail:'activate_on_demand()', sub:'Language capability · async operation'},
  {id:'debug', label:'Debug & test', title:'Understand what is happening.', description:'The planned shared debugging and testing experience brings breakpoints, local variables and test results together without duplicating the IDE core.', link:'/docs/architecture', filename:'service.rs', lines:[
    ['comment','// Illustrative debugging session'],
    ['keyword','fn activate(service: &mut Service) -> Result<()> {'],
    ['','    let config = service.config();'],
    ['active','    service.initialize(config)?;'],
    ['','    service.start()?;'],
    ['','    Ok(())'],
    ['keyword','}']
  ], panel:'DEBUGGER CONCEPT', detail:'service.initialize(config)', sub:'Breakpoint · local variables'},
  {id:'ai', label:'AI assistance', title:'Keep control of every change.', description:'AI is planned as a native capability with scoped context, explicit tool permissions and reviewable edits. It is not required for basic editing.', link:'/docs/vision', filename:'session.rs', lines:[
    ['comment','// Illustrative proposed change'],
    ['keyword','fn review(change: ProposedEdit) -> Decision {'],
    ['remove','-   change.apply();'],
    ['add','+   if change.is_approved() {'],
    ['add','+       change.apply();'],
    ['add','+   }'],
    ['','    Decision::Reviewed'],
    ['keyword','}']
  ], panel:'CHANGE REVIEW CONCEPT', detail:'Review proposed edits', sub:'User approval · no automatic execution'}
];

export function EditorConcept({scene = scenes[0]}) {
  return <figure className="ax-editor" aria-label={scene.label + ' illustrative editor concept'}>
    <div className="ax-window"><span className="ax-dots" aria-hidden="true">● ● ●</span><span>sorite / workspace</span><span>CONCEPT</span></div>
    <div className="ax-editor-body">
      <div className="ax-rail" aria-hidden="true"><span>▤</span><span>⌕</span><span>⑂</span><span>▷</span><span>▦</span></div>
      <aside className="ax-files"><b>EXPLORER</b><div>⌄ workspace</div><div>　⌄ src</div><div className="ax-selected">　　◆ {scene.filename}</div><div>　　◇ lib.rs</div><div>　▤ Cargo.toml</div><div>　▤ README.md</div></aside>
      <div className="ax-code-area"><div className="ax-tabs"><span>{scene.filename}</span><span>lib.rs</span></div>
        <div className="ax-code">{scene.lines.map(([kind,line],i)=><div key={i} className={'ax-line '+kind}><span className="ax-number">{i+1}</span><code>{line || ' '}</code></div>)}</div>
        <div className="ax-insight"><small>{scene.panel}</small><strong>{scene.detail}</strong><span>{scene.sub}</span></div>
        <div className="ax-terminal"><b>OUTPUT / CONCEPT</b><span>Illustrative session · no code executed</span></div>
      </div>
    </div>
    <div className="ax-status"><span>⑂ main</span><span>Rust　 UTF-8　 Concept UI</span></div>
    <figcaption>Design concept — not a screenshot of a released IDE.</figcaption>
  </figure>;
}

export default function WorkspaceShowcase() {
  // The navbar links to /#features; register the id so link checking sees it.
  useBrokenLinks().collectAnchor('features');
  const [index,setIndex] = useState(0);
  const scene=scenes[index];
  const step=delta=>setIndex(i=>(i+delta+scenes.length)%scenes.length);
  return <section className="ax-band ax-showcase" id="features" data-reveal aria-labelledby="showcase-title">
    <div className="product-container ax-feature-layout">
      <div className="ax-feature-copy">
        <div className="product-kicker">THE DEVELOPMENT EXPERIENCE</div>
        <h2 id="showcase-title">{scene.title}</h2><p>{scene.description}</p>
        <Link to={scene.link}>Explore the design →</Link>
        <div className="ax-controls" role="group" aria-label="Choose a concept">
          {scenes.map((item,i)=><button key={item.id} type="button" aria-pressed={i===index} onClick={()=>setIndex(i)}>{item.label}</button>)}
        </div>
        <div className="ax-arrows"><button type="button" onClick={()=>step(-1)} aria-label="Previous concept">‹</button><span aria-live="polite">{index+1} / {scenes.length}</span><button type="button" onClick={()=>step(1)} aria-label="Next concept">›</button></div>
      </div>
      <EditorConcept scene={scene}/>
    </div>
  </section>;
}
