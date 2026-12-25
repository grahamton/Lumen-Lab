// The moving pictures play only while they are on screen, and not for people who asked for less motion.
{
  const small = matchMedia('(max-width: 720px)').matches ? '-small' : '';
  const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
  for (const video of document.querySelectorAll('video')) {
    const button = video.parentElement.querySelector('.pause');
    let wanted = !calm;
    const play = () => {
      if (!video.getAttribute('src')) video.src = `/${video.dataset.name}${small}.mp4`;
      video.play().catch(() => {});
    };
    const label = () => { button.textContent = video.paused ? 'Play' : 'Pause'; };
    video.addEventListener('play', label);
    video.addEventListener('pause', label);
    button.addEventListener('click', () => {
      wanted = video.paused;
      if (wanted) play(); else video.pause();
    });
    new IntersectionObserver((entries) => {
      if (entries.at(-1).isIntersecting && wanted) play(); else video.pause();
    }, { rootMargin: '200px' }).observe(video);
    label();
  }
}
