const brand = require('./src/brand.json');

module.exports = {
  title: brand.name,
  tagline: brand.tagline,
  favicon: 'img/mark.svg',
  url: 'https://rowan-smith.github.io',
  baseUrl: '/legendary-rotary-phone/',
  organizationName: 'rowan-smith',
  projectName: 'legendary-rotary-phone',
  onBrokenLinks: 'throw',
  markdown: { mermaid: true },
  themes: ['@docusaurus/theme-mermaid'],
  presets: [['classic', {
    docs: { routeBasePath: 'docs', sidebarPath: './sidebars.js' },
    blog: false,
    theme: { customCss: './src/css/custom.css' },
  }]],
  themeConfig: {
    colorMode: { defaultMode: 'dark', respectPrefersColorScheme: true, disableSwitch: false },
    navbar: {
      title: brand.name,
      logo: { alt: `${brand.name} mark`, src: 'img/mark.svg' },
      items: [
        { to: '/', position: 'left', label: 'Home', exact: true },
        { type: 'docSidebar', sidebarId: 'main', position: 'left', label: 'Docs' },
        { to: '/#features', position: 'left', label: 'Features' },
        { to: '/downloads', position: 'right', label: 'Downloads' },
        { href: 'https://github.com/rowan-smith/legendary-rotary-phone', label: 'GitHub', position: 'right' },
      ],
    },
    footer: {
      style: 'dark',
      links: [
        { title: 'Explore', items: [{ label: 'Vision', to: '/docs/vision' }, { label: 'Architecture', to: '/docs/architecture' }, { label: 'Performance', to: '/docs/performance' }] },
        { title: 'Project', items: [{ label: 'Downloads', to: '/downloads' }, { label: 'GitHub', href: 'https://github.com/rowan-smith/legendary-rotary-phone' }, { label: 'Contributing', href: 'https://github.com/rowan-smith/legendary-rotary-phone/blob/main/CONTRIBUTING.md' }] },
      ],
      copyright: `${brand.name} · Community project · AGPL-3.0-or-later`,
    },
  },
};
