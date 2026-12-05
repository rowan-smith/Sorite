module.exports = {
  title: 'IDE Platform',
  url: 'https://rowan-smith.github.io',
  baseUrl: '/legendary-rotary-phone/',
  organizationName: 'rowan-smith',
  projectName: 'legendary-rotary-phone',
  onBrokenLinks: 'throw',
  markdown: { mermaid: true },
  themes: ['@docusaurus/theme-mermaid'],
  presets: [['classic', { docs: { routeBasePath: '/', sidebarPath: './sidebars.js' }, blog: false }]],
  themeConfig: { navbar: { title: 'IDE Platform', items: [{ type: 'docSidebar', sidebarId: 'main', position: 'left', label: 'Documentation' }, { href: 'https://github.com/rowan-smith/legendary-rotary-phone', label: 'GitHub', position: 'right' }] } },
};
