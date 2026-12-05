import React from 'react';
import Layout from '@theme/Layout';
import Link from '@docusaurus/Link';
import PointerField from '../components/PointerField';
import brand from '../brand.json';

const features = [
  {number: '01', title: 'Performance by design', text: 'Fast startup, responsive editing and bounded resource use are architectural goals, not afterthoughts.', to: '/docs/performance'},
  {number: '02', title: 'One core, many languages', text: 'A shared editor and workspace foundation with language-specific intelligence loaded as needed.', to: '/docs/architecture'},
  {number: '03', title: 'Extensible from the start', text: 'A planned extension architecture with theming, language capabilities and explicit trust boundaries.', to: '/docs/architecture'},
  {number: '04', title: 'AI with intention', text: 'Integrated AI assistance designed around reviewable edits, user control and workspace trust.', to: '/docs/vision'},
];

function ArchitecturePreview() {
  return (
    <figure className="product-preview" aria-label="Conceptual architecture showing language services sharing an IDE core">
      <div className="preview-top"><span className="preview-dot"/><span>{brand.name.toUpperCase()} / SYSTEM DESIGN</span><span>01</span></div>
      <div className="preview-body">
        <div className="preview-label">APPLICATION</div>
        <div className="preview-node preview-main"><strong>IDE workspace</strong><small>Editing · navigation · tools</small></div>
        <div className="preview-connector"/>
        <div className="preview-label">FOUNDATION</div>
        <div className="preview-node preview-core"><strong>Shared core</strong><small>Rust preferred · performance-first</small></div>
        <div className="preview-connector"/>
        <div className="preview-label">ON-DEMAND CAPABILITIES</div>
        <div className="preview-modules">
          <div className="preview-node">Languages</div><div className="preview-node">Extensions</div><div className="preview-node">AI services</div>
        </div>
      </div>
      <figcaption>Conceptual architecture — not an implementation screenshot.</figcaption>
    </figure>
  );
}

export default function Home() {
  return (
    <Layout title="A better foundation for development" description="An open-source, performance-first modular IDE platform in development.">
      <main className="product-site product-home">
        <PointerField>
        <header className="product-hero">
          <div className="product-container product-hero-grid">
            <div>
              <div className="product-status"><span/> {brand.status}</div>
              <div className="brand-wordmark">{brand.name}<span> / IDE</span></div>
              <h1>Make every<br/><em>keystroke count.</em></h1>
              <p className="product-lead">A modular IDE built around the idea that powerful language intelligence and a responsive developer experience should go hand in hand.</p>
              <div className="product-actions">
                <Link className="button button--primary button--lg" to="/downloads">Downloads <span aria-hidden="true">↓</span></Link>
                <Link className="button button--outline button--secondary button--lg" to="/docs">Read the docs <span aria-hidden="true">→</span></Link>
              </div>
              <p className="product-meta">AGPL-3.0-or-later · No public builds yet</p>
            </div>
            <ArchitecturePreview/>
          </div>
        </header>
        <section className="product-container product-section" aria-labelledby="principles">
          <div className="product-kicker">THE APPROACH</div>
          <h2 id="principles">Power without the overhead.</h2>
          <p className="product-section-lead">Four principles guide the platform's design.</p>
          <div className="product-features">
            {features.map(feature => <Link key={feature.number} className="product-feature" to={feature.to}><span className="product-feature-number">{feature.number}</span><h3>{feature.title}</h3><p>{feature.text}</p><span className="product-feature-link">Learn more →</span></Link>)}
          </div>
        </section>
        <section className="product-container product-section">
          <div className="product-community">
            <div><div className="product-kicker">BUILD IN THE OPEN</div><h2>Build the IDE you want to use.</h2><p>Explore the design decisions, follow development or contribute to the project.</p></div>
            <div className="product-actions"><Link className="button button--primary" to="/docs">Explore documentation</Link><Link className="button button--outline button--secondary" href="https://github.com/rowan-smith/legendary-rotary-phone">View GitHub</Link></div>
          </div>
        </section>
        </PointerField>
      </main>
    </Layout>
  );
}
