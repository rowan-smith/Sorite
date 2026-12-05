import React from 'react';
import Layout from '@theme/Layout';
import Link from '@docusaurus/Link';
import brand from '../brand.json';

export default function Downloads() {
  return (
    <Layout title="Downloads" description={`Release availability and downloads for ${brand.name}.`}>
      <main className="product-site product-container product-section download-page">
        <div className="product-kicker">GET THE IDE</div>
        <h1>Downloads</h1>
        <p className="product-lead">Official releases will be published here when installable builds are available.</p>
        <section className="download-panel" aria-labelledby="release-status">
          <div className="product-status"><span/> In development</div>
          <h2 id="release-status">No public release yet</h2>
          <p>A first MVP can be built from source and has been run on Linux. Installers, supported platforms and system requirements have not been established yet.</p>
          <div className="product-actions">
            <Link className="button button--primary" href="https://github.com/rowan-smith/legendary-rotary-phone/releases">GitHub releases</Link>
            <Link className="button button--outline button--secondary" to="/docs/getting-started/building">Build from source</Link>
          </div>
        </section>
        <p className="product-meta">For source code and development updates, visit the <Link href="https://github.com/rowan-smith/legendary-rotary-phone">project repository</Link>.</p>
      </main>
    </Layout>
  );
}
