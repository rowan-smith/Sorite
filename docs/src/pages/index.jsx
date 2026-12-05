import React from 'react';
import Layout from '@theme/Layout';
import Link from '@docusaurus/Link';
import PointerField from '../components/PointerField';
import ScrollEffects from '../components/ScrollEffects';
import WorkspaceShowcase, {EditorConcept} from '../components/WorkspaceShowcase';
import brand from '../brand.json';

export default function Home() {
  return <Layout title="Make every keystroke count" description="A performance-first modular IDE in development.">
    <main className="product-site product-home ax-home">
      <ScrollEffects>
        <PointerField>
          <header className="ax-hero">
            <div className="ax-ambient" aria-hidden="true"/>
            <div className="product-container ax-hero-inner">
              <div className="product-status"><span/> Open source · In development</div>
              <h1>The IDE for<br/><em>your next idea.</em></h1>
              <p className="product-lead">Deep language intelligence. A modular foundation. Designed to keep you in your flow, not waiting on your tools.</p>
              <div className="product-actions"><Link className="button button--primary button--lg" to="/downloads">Download Axiom ↓</Link><Link className="button button--outline button--secondary button--lg" to="/docs">Explore documentation →</Link></div>
              <p className="product-meta">AGPL-3.0-or-later · No public builds yet</p>
              <div className="ax-hero-editor"><EditorConcept/></div>
            </div>
          </header>
        </PointerField>
        <div className="ax-strip"><div className="product-container"><span>ONE SHARED CORE</span><span>LANGUAGE-SPECIFIC INTELLIGENCE</span><span>PERFORMANCE FIRST</span><span>OPEN SOURCE</span></div></div>
        <WorkspaceShowcase/>
        <section className="ax-band ax-performance" data-reveal>
          <div className="product-container ax-feature-layout ax-reverse">
            <div className="ax-architecture-visual" role="img" aria-label="Conceptual architecture: one shared core supports independently activated language, extension and AI capabilities">
              <div className="ax-orbit ax-orbit-outer"/><div className="ax-orbit ax-orbit-inner"/>
              <div className="ax-core">◆<strong>Shared core</strong><small>Editing · workspace · tools</small></div>
              <span className="ax-satellite ax-sat-one">Languages</span><span className="ax-satellite ax-sat-two">Extensions</span><span className="ax-satellite ax-sat-three">AI services</span>
              <span className="ax-visual-caption">Architecture concept</span>
            </div>
            <div className="ax-feature-copy"><div className="product-kicker">PERFORMANCE BY DESIGN</div><h2>Power without the overhead.</h2><p>One reusable foundation, with language capabilities activated when needed. Fast startup, low resource use and responsive editing are design requirements.</p><p>We will measure these goals against real workloads rather than claim performance we haven't demonstrated.</p><Link to="/docs/performance">Read our performance approach →</Link></div>
          </div>
        </section>
        <section className="ax-band ax-open" data-reveal><div className="product-container ax-open-inner"><div className="product-kicker">BUILD IN THE OPEN</div><h2>Help shape a better IDE.</h2><p>Follow the engineering decisions, explore the architecture and contribute to the project from the beginning.</p><div className="product-actions"><Link className="button button--primary button--lg" to="/docs">Read the docs</Link><Link className="button button--outline button--secondary button--lg" href="https://github.com/rowan-smith/legendary-rotary-phone">View GitHub ↗</Link></div><small>{brand.name} is a provisional identity for the project.</small></div></section>
      </ScrollEffects>
    </main>
  </Layout>;
}
