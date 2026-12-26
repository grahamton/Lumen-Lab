// Counts visits, clicks to other sites and downloads, in rainbowfetch's OpenPanel project.
// Off when the browser asks not to be tracked, and anywhere but the public site.
(() => {
  if (location.hostname !== 'lumenlab.rainbowfetch.com') return;
  if (navigator.globalPrivacyControl || navigator.doNotTrack === '1') return;
  window.op = window.op || function () { (window.op.q = window.op.q || []).push([].slice.call(arguments)); };
  window.op('init', {
    clientId: 'dbbe5f03-7162-4756-8b6b-8b6d72a9f486',
    trackScreenViews: true,
    trackOutgoingLinks: true,
    trackAttributes: true, // sends the name in a link's data-track
  });
  const sdk = document.createElement('script');
  sdk.src = 'https://openpanel.dev/op1.js';
  sdk.async = true;
  document.head.append(sdk);
})();
