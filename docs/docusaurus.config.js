module.exports = {
  title: 'IDE Platform',
  tagline: 'A modular IDE. Engineered for responsiveness.',
  favicon: 'img/mark.svg',
  url: 'https://rowan-smith.github.io',
  baseUrl: '/legendary-rotary-phone/',
  organizationName: 'rowan-smith',
  projectName: 'legendary-rotary-phone',
  onBrokenLinks: 'throw',
  markdown: { mermaid: true },
  themes: ['@docusaurus/theme-mermaid'],
  presets: [['classic', {
    docs: { routeBasePath: '/', sidebarPath: './sidebars.js' },
    blog: false,
    theme: { customCss: './src/css/custom.css' },
  }]],
  themeConfig: {
    colorMode: { defaultMode: 'dark', respectPrefersColorScheme: true, disableSwitch: false },
    navbar: {
      title: 'IDE Platform',
      logo: { alt: 'IDE Platform mark', src: 'img/mark.svg' },
      items: [
        { type: 'docSidebar', sidebarId: 'main', position: 'left', label: 'Documentation' },
        { href: 'https://github.com/rowan-smith/legendary-rotary-phone', label: 'GitHub', position: 'right' },
      ],
    },
    footer: {
      style: 'dark',
      links: [
        { title: 'Explore', items: [{ label: 'Vision', to: '/vision' }, { label: 'Architecture', to: '/architecture' }, { label: 'Performance', to: '/performance' }] },
        { title: 'Project', items: [{ label: 'GitHub', href: 'https://github.com/rowan-smith/legendary-rotary-phone' }, { label: 'Contributing', href: 'https://github.com/rowan-smith/legendary-rotary-phone/blob/main/CONTRIBUTING.md' }] },
      ],
      copyright: 'IDE Platform · Community project · AGPL-3.0-or-later',
    },
  },
};
