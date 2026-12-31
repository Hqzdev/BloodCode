// BloodCode Round. Original 24-unit drawings. Run from packages/desktop:
// node scripts/bloodcode-round.mjs [optional SVG export directory]
import fs from 'node:fs'
import path from 'node:path'
import {fileURLToPath} from 'node:url'
import { layers } from './bloodcode-actions.mjs'
export const shapes = []
const registered = new Set()
const line = (d,w=2.2) => '<path d="'+d+'" fill="none" stroke="currentColor" stroke-width="'+w+'" stroke-linecap="round" stroke-linejoin="round"/>'
const solid = d => '<path d="'+d+'" fill="currentColor"/>'
const ring = (x=12,y=12,r=9.1) => 'M'+(x-r)+' '+y+'a'+r+' '+r+' 0 1 0 '+(r*2)+' 0a'+r+' '+r+' 0 1 0 -'+(r*2)+' 0Z'
const dot = (x,y,r=1.4) => solid(ring(x,y,r))
const box = (x=3,y=3,w=18,h=18,r=4) =>
  'M'+(x+r)+' '+y+'h'+(w-r*2)+'q'+r+' 0 '+r+' '+r+'v'+(h-r*2)+'q0 '+r+' -'+r+' '+r+'h-'+(w-r*2)+'q-'+r+' 0 -'+r+' -'+r+'v-'+(h-r*2)+'q0 -'+r+' '+r+' -'+r+'Z'
function add(names,...body) {
  const ids=names.split(' ')
  for (const key of ids) {
    if (registered.has(key) || !/^[a-z0-9-]+$/.test(key)) throw Error(key)
    registered.add(key)
  }
  shapes.push({id:ids[0],ids,body:body.map(b=>b.startsWith('<')?b:line(b)).join('')})
}

// The first row is the desktop title bar and composer.
add('menu',line('M3 6H21M3 12H15M3 18H19',2.6))
add('sessions-stack',line(box(2.5,7,19,14,4)+'M6 3.2H18M8.5 12H15.5'))
const lens=ring(10.4,10.4,7.45)+'M16.1 16.1L21 21'
add('magnifying-glass kit-search',line(lens,2.35))
add('clock kit-clock',ring()+'M12 6.7V11.4Q12 12.2 12.8 12.6L16.2 14.4')
const pen='M4 15.2L15.4 3.8C18.4 .8 23.1 5.6 20.2 8.6L8.8 20L4.5 21Q2.6 21.4 3 19.5ZM13.7 5.5L18.5 10.3'
add('draft-pencil edit edit-small-2',pen)
add('plus kit-plus kit-diff-plus',line('M4 12H20M12 4V20',2.65))
add('folder kit-folder', 'M2.5 7Q2.5 3.5 6 3.5H8.2Q9.7 3.5 10.8 5L12 6.5H18Q21.5 6.5 21.5 10V16.5Q21.5 20.5 17.5 20.5H6.5Q2.5 20.5 2.5 16.5ZM3 10H21')
add('house', 'M3 11Q3 9 4.6 7.8L10 3.5Q12 2 14 3.5L19.4 7.8Q21 9 21 11V17Q21 21 17.5 21H15V15.5Q15 14 13.5 14H10.5Q9 14 9 15.5V21H6.5Q3 21 3 17Z')
add('outline-mic kit-mic',box(8.6,2.5,6.8,12,3.4)+'M4.6 11.3C4.6 20.4 19.4 20.4 19.4 11.3M12 18.5V21.5')
add('arrow-up kit-scroll-arrow-up',line('M12 20.5V4.2M4.8 11L11 4.3Q12 3.2 13 4.3L19.2 11',2.55))
add('stop',solid(box(4.3,4.3,15.4,15.4,4.1)))
add('chevron-down outline-chevron-down kit-chevron-down select-chevron panel-tree-chevron-down',line('M6.2 9.5L10.6 14Q12 15.4 13.4 14L17.8 9.5',2.45))
add('close dialog-close outline-xmark kit-close toast-close',line('M5.6 5.6L18.4 18.4M18.4 5.6L5.6 18.4',2.55))
add('close-small xmark-small',line('M7 7L17 17M17 7L7 17',2.55))
add('check kit-check todo-completed line-comment-check',line('M3.8 12.5L8.3 17Q9.2 17.9 10.2 16.8L20.3 6.5',2.6))
add('check-small kit-check-small tiles-pip-done-check',line('M6.5 12.5L10.2 16L17.8 8',2.6))
add('plus-small line-comment-plus',line('M6 12H18M12 6V18',2.5))
add('minus dash kit-dash kit-minus checkbox-dash',line('M4.7 12H19.3',2.5))
add('dash-bold',line('M5 12H19',3.7))
add('outline-dots line-comment-overflow',dot(4.6,12,1.85),dot(12,12,1.85),dot(19.4,12,1.85))
add('arrow-left outline-arrow-left review-arrow-left kit-scroll-arrow-left','M20 12H4M10.5 5L4 11Q3 12 4 13L10.5 19')
add('arrow-right outline-arrow-right review-arrow-right kit-scroll-arrow-right kit-arrow-right','M4 12H20M13.5 5L20 11Q21 12 20 13L13.5 19')
add('arrow-down kit-scroll-arrow-down jump-arrow-capsule jump-arrow-compact jump-arrow-crisp jump-arrow-soft','M12 4V20M5 13.5L11 20Q12 21 13 20L19 13.5')
add('arrow-up-right outline-arrow-up-right','M5 19L18.7 5.3M6.5 5H17Q19 5 19 7V17.5')
add('chevron-up kit-chevron-up','M6 14.5L10.6 10Q12 8.6 13.4 10L18 14.5')
add('chevron-right outline-chevron-right kit-chevron-right panel-tree-chevron-right menu-v2-chevron','M9.5 6L14 10.5Q15.5 12 14 13.5L9.5 18')
add('chevron-left kit-chevron-left','M14.5 6L10 10.5Q8.5 12 10 13.5L14.5 18')
add('chevron-double-right kit-chevrons-right','M4 6L9 11Q10 12 9 13L4 18M13 6L18 11Q19 12 18 13L13 18')
add('chevron-double-left kit-chevrons-left','M20 6L15 11Q14 12 15 13L20 18M11 6L6 11Q5 12 6 13L11 18')
add('selector chevron-grabber-vertical','M7 9L11 5Q12 4 13 5L17 9M7 15L11 19Q12 20 13 19L17 15')
add('enter','M20 5V10Q20 14 16 14H4M9 8.7L3.8 14L9 19.3')
add('align-right','M3 12H15M10 7L15 12L10 17M20 4V20')
add('arrow-down-to-line','M12 3V15M6.4 9.5L12 15.5L17.6 9.5M5 20.5H19')
add('download titlebar-download','M12 3V14.5M7 9.5L12 14.5L17 9.5M3 15.5V17Q3 21 7 21H17Q21 21 21 17V15.5')
add('arrow-undo-down','M4 5V10Q4 16 10 16H20M15.5 11.5L20 16L15.5 20.5')
add('outline-undo','M8 4L3 9L8 14M3.5 9H14Q21 9 21 16V19')
add('refresh','M4 9A8.2 8.2 0 0 1 18.5 6.7L20.5 9M20.5 4V9H15.5M20 15A8.2 8.2 0 0 1 5.5 17.3L3.5 15M3.5 20V15H8.5')
add('reset outline-reset','M3 4V10H9M3.5 9.7A8.8 8.8 0 1 1 4.5 16')
add('outline-rotate-clockwise','M21 4V10H15M20.5 9.7A8.8 8.8 0 1 0 19.5 16')
add('expand outline-expand kit-fit files-full-width','M3 9V6Q3 3 6 3H9M15 3H18Q21 3 21 6V9M21 15V18Q21 21 18 21H15M9 21H6Q3 21 3 18V15')
add('collapse media-exit-fullscreen','M3 9H7Q9 9 9 7V3M15 3V7Q15 9 17 9H21M21 15H17Q15 15 15 17V21M9 21V17Q9 15 7 15H3')
add('outline-maximize','M14 3H21V10M21 3L14 10M3 14V21H10M3 21L10 14')
add('outline-arrow-to-corner-top-right','M6 18L20 4M11 4H20V13M4 13V17Q4 20 7 20H11')
add('square-arrow-top-right outline-square-arrow','M10 4H7Q3 4 3 8V17Q3 21 7 21H16Q20 21 20 17V14M14 3H21V10M21 3L11 13')
add('magnifier-plus outline-magnifier-plus',lens+'M7.5 10.4H13.3M10.4 7.5V13.3')
add('magnifier-minus outline-magnifier-minus',lens+'M7.5 10.4H13.3')
add('magnifying-glass-menu panel-filter-search',ring(10,10,7)+'M15 15L21 21M7 8.5H13M7 12H10')

// Tools, settings and conversation.
const pane=box(2.5,4,19,16,4)
const smallpane=box(3,3.5,18,17,4.5)
const chevron='M7 9L10.5 12L7 15M13 15.5H17'
add('terminal console outline-console terminal-tab',pane+chevron)
add('terminal-active',pane+chevron+'M8 5H16')
add('prompt tiles-prompt-14','M5 5L11 11Q12 12 11 13L5 19M13 19H20')
add('settings-gear','M10.3 2.6Q12 1.6 13.7 2.6L15 4.1L18.5 4.6Q20 4.9 20 6.4L20 9L21.4 11Q22 12 21.4 13L20 15L20 17.6Q20 19.1 18.5 19.4L15 19.9L13.7 21.4Q12 22.4 10.3 21.4L9 19.9L5.5 19.4Q4 19.1 4 17.6V15L2.6 13Q2 12 2.6 11L4 9V6.4Q4 4.9 5.5 4.6L9 4.1Z'+ring(12,12,3.4))
add('sliders outline-sliders','M3 7H7M13 7H21M3 17H11M17 17H21'+ring(10,7,2.8)+ring(14,17,2.8))
add('appearance','M12 2.6C6.7 2.6 2.6 6.6 2.6 11.8C2.6 17.7 7 21.4 12 21.4C14.9 21.4 15.5 19.9 14.3 18C12.7 15.3 15.1 14 17 14C20.4 14 21.4 12.3 21.4 10.8C21.4 5.9 16.8 2.6 12 2.6Z',dot(7.5,11),dot(11,7.3),dot(16,8.8))
add('notifications','M12 3C7.8 3 6 6.2 6 9V10.7C6 13.4 3.7 14.6 3.7 16.2Q3.7 18 6.5 18H17.5Q20.3 18 20.3 16.2C20.3 14.6 18 13.4 18 10.7V9C18 6.2 16.2 3 12 3ZM9.5 20.8Q12 22.6 14.5 20.8')
add('keyboard kit-keyboard',line(pane+'M8 15.5H16',2.1),...[7,12,17].flatMap(x=>[dot(x,8.5,1.14),dot(x,12,1.14)]))
add('server',box(3,3,18,8,3.3)+box(3,13,18,8,3.3)+'M7 7H10M7 17H10',dot(17,7,1.1),dot(17,17,1.1))
add('providers',box(3,3,7.5,7.5,2.8)+box(13.5,13.5,7.5,7.5,2.8)+'M14 6.8H16.5Q20 6.8 20 10M10 17H7Q4 17 4 14')
add('models', 'M10.3 3.4Q12 2.4 13.7 3.4L20.4 7Q22 8 20.4 9L13.7 12.6Q12 13.6 10.3 12.6L3.6 9Q2 8 3.6 7ZM3 13L10 16.8Q12 17.9 14 16.8L21 13M3 17.4L10 21Q12 22 14 21L21 17.4')
add('extensions','M3 8Q3 5 6 5H8.5C8.5 .5 14.5 .5 14.5 5H16Q19 5 19 8V10C23.6 10 23.6 16 19 16V18Q19 21 16 21H13C13 16.5 7.5 16.5 7.5 21H6Q3 21 3 18V15C7.4 15 7.4 9.7 3 9.7Z')
add('flask','M8.5 3H15.5M10 3V9L4.4 17.2Q2.2 21 6.4 21H17.6Q21.8 21 19.6 17.2L14 9V3M7 14.5Q9.7 13.2 12 14.5T17 14.5')
add('cube','M10 3Q12 2 14 3L19.4 6Q21 6.9 21 9V15Q21 17 19.4 18L14 21Q12 22 10 21L4.6 18Q3 17 3 15V9Q3 7 4.6 6ZM3.8 7.3L12 12L20.2 7.3M12 12V21')
add('monitor',box(2.5,3,19,13.5,3.8)+'M12 17V21M7.5 21H16.5')
add('outline-pair',box(2,4,12,12,3)+'M5 20H10'+box(16.5,8,6,13,2.2))
add('globe outline-globe',ring()+'M3 12H21M12 3C6.6 7 6.6 17 12 21C17.4 17 17.4 7 12 3Z')
add('outline-globe-plus','M11 20.8A9 9 0 1 1 20.8 10M3 12H13M12 3Q5.5 11 11 20M12 3Q15.5 6 15.5 10M14 17H22M18 13V21')
add('outline-cookie','M20.7 12A8.9 8.9 0 1 1 12 3C11.7 6.5 13.9 8 16 8C16.3 10.5 18.3 12 20.7 12Z',dot(8.1,10),dot(10.2,15.6),dot(15.6,15.3,1))
add('lock kit-lock',box(4,10,16,11,3.5)+'M7.5 10V7A4.5 4.5 0 0 1 16.5 7V10M12 14.6V16.6')
const shield='M10.6 2.8Q12 2.2 13.4 2.8L19 5Q21 5.8 20.7 8.3C20.1 15 17.6 18.4 13.1 21Q12 21.6 10.9 21C6.4 18.4 3.9 15 3.3 8.3Q3 5.8 5 5Z'
add('shield',shield)
add('shield-check tiles-shield-check-14',shield+'M8.3 11.7L11 14.4L15.8 9.5')
add('info kit-info kit-field-info tiles-info-14',ring()+'M11 11H12V16M10 16H14',dot(12,7.55,1.3))
const ask=ring()+'M9 9C9 5.5 15.5 5.6 15.1 9.4C14.8 11.9 12 11.1 12 13.3'
add('help',ask,dot(12,17))
add('help-bold',line(ask,2.7),dot(12,17,1.5))
const warn='M10 4.7Q12 1.2 14 4.7L21 17Q22.7 20.5 18.5 20.5H5.5Q1.3 20.5 3 17ZM12 9V12.7'
add('warning kit-warning',warn,dot(12,16.6,1.22))
add('warning-bold',line(warn,2.75),dot(12,16.6,1.28))
add('circle-exclamation',ring()+'M12 7V12.5',dot(12,16.7))
add('outline-hexagonal-warning','M8 3H16Q17.6 3 18.5 4.8L21.5 10.6Q22.2 12 21.5 13.4L18.5 19.2Q17.6 21 16 21H8Q6.4 21 5.5 19.2L2.5 13.4Q1.8 12 2.5 10.6L5.5 4.8Q6.4 3 8 3ZM12 7V12.3',dot(12,16.4))
add('circle-x circle-xmark kit-circle-x subagent-failed',ring()+'M9 9L15 15M9 15L15 9')
add('circle-check kit-circle-check subagent-completed',ring()+'M7.8 12.1L10.8 15L16.5 9.3')
add('circle-check-bold',line(ring()+'M7.8 12.1L10.8 15L16.5 9.3',2.8))
add('circle-ban-sign todo-cancelled',ring()+'M5.8 5.8L18.2 18.2')
add('circle-ban-sign-bold',line(ring()+'M5.8 5.8L18.2 18.2',2.8))
add('comment speech-bubble','M3 10Q3 3.5 10 3.5H14Q21 3.5 21 10V12Q21 18.2 14 18.2H10L5.5 21Q4.4 21.6 4.4 20.1V16.5Q3 15.2 3 12ZM8 9.5H16M8 13.2H12')
add('bubble-5','M7.4 18.7C4.5 17.7 2.5 15 2.5 11.5C2.5 6.7 6.3 3 12 3C17.7 3 21.5 6.7 21.5 11.5C21.5 16 18 20 12 20L6 21Z',...[8,12,16].map(x=>dot(x,11.7,1)))
add('new-session', 'M10 4H8Q3 4 3 9V14Q3 19 8 19H9L14 21V19H16Q21 19 21 14V12M13.5 6H21.5M17.5 2V10')
add('new-session-active',ring()+'M8 12H16M12 8V16')
add('link','M9.6 8.1L12.8 4.8A4.6 4.6 0 0 1 19.3 11.3L16 14.6M8 9.4L4.7 12.7A4.6 4.6 0 0 0 11.2 19.2L14.5 15.9M9 15L15 9')
add('share outline-share',line(ring(6,12,3)+ring(18,5.2,3)+ring(18,18.8,3)+'M8.7 10.5L15.3 6.7M8.7 13.5L15.3 17.3',2))
add('copy outline-copy kit-copy',box(8,8,13,13,3.5)+'M15.8 5.4Q15 2.8 12.5 2.8H6.5Q2.8 2.8 2.8 6.5V12.5Q2.8 15 5.4 15.8')
add('trash outline-trash','M3 6H21M9 6V4.5Q9 2.5 11 2.5H13Q15 2.5 15 4.5V6M5.4 6L6.2 18Q6.4 21 9.5 21H14.5Q17.6 21 17.8 18L18.6 6M10 10V17M14 10V17')
add('pin','M11 3L21 13M13 5L7.5 9L4 9.2L14.8 20L15 16.5L19 11M9.5 14.5L3 21')
add('outline-quote','M10 7H7Q4 7 4 10V13Q4 15 6 15H9Q9 18 5 19M20 7H17Q14 7 14 10V13Q14 15 16 15H19Q19 18 15 19')
add('outline-text','M4 8V6Q4 4 6 4H18Q20 4 20 6V8M12 4V20M8 20H16')
add('text-wrap files-wrap-lines','M3 6H21M3 11H17A4 4 0 0 1 17 19H12M14.8 16.3L12 19L14.8 21.7M3 17H7')
add('bullet-list outline-list-changelog','M9 5.5H21M9 12H18M9 18.5H21',...[5.5,12,18.5].map(y=>dot(4,y,1.45)))
add('checklist','M3 6L5 8L8 4.5M12 6H21M3 13L5 15L8 11.5M12 13H21M12 19H18')
add('task',box()+'M7.8 12L10.5 14.7L16.6 8.6')
add('status todo-pending',ring())
add('status-active subagent-updated',ring(),dot(12,12,4))
add('todo-in-progress',ring(),solid('M12 6A6 6 0 0 1 12 18Z'))
add('eye outline-eye kit-eye','M3 10.5Q12 -2 21 10.5Q22 12 21 13.5Q12 26 3 13.5Q2 12 3 10.5Z'+ring(12,12,3.1))
add('eye-off outline-eye-slash kit-eye-off','M3 3L21 21M6.6 6.8Q4.4 8 2.5 12Q8.2 21.5 16.8 17.6M10.5 5.2Q17 4.4 21.5 12L19.4 15.2M9.5 9.7A3.4 3.4 0 0 0 14.3 14.5')
add('outline-steer','M6 20V16Q6 11 11 11H20M14.5 5.5L20 11L14.5 16.5')

// Editor and workspace.
add('open-file kit-folder-open','M3 15.5V7Q3 3 7 3H9L12 6H17.5Q20.5 6 20.5 8M3 18L5.6 12Q6.5 10 9 10H20Q22.5 10 21.5 13L19.5 18Q18.8 21 16 21H6Q2 21 3 18Z')
add('folder-add-left','M3 10V7Q3 4 6 4H9L12 7H18Q21 7 21 10V17Q21 20 18 20H12M2 17H10M6 13V21')
add('archive',box(2.5,3,19,5.5,2.3)+'M4.2 9V17Q4.2 21 8 21H16Q19.8 21 19.8 17V9M9.3 13H14.7')
const sheet='M4.5 7Q4.5 2.5 9 2.5H13Q14.2 2.5 15.3 3.6L18.5 6.8Q19.5 7.8 19.5 9V17Q19.5 21.5 15 21.5H9Q4.5 21.5 4.5 17ZM13 3V6Q13 9 16 9H19'
add('file-document kit-file-text files-read-rendered',sheet+'M8.5 13H15.5M8.5 17H12')
add('file kit-file',sheet)
add('file-code kit-file-code',line(sheet+'M10.6 12.5L8.3 15L10.6 17.5M13.4 12.5L15.7 15L13.4 17.5',1.9))
add('file-tree filetree panel-filetree files-placeholder-tree','M5 4V15Q5 18 8 18H10M5 6H10'+box(12.5,3,8.5,6,2.5)+box(12.5,15,8.5,6,2.5))
add('file-tree-active','M5 4V15Q5 18 8 18H10M5 6H10',solid(box(12.5,2,9,8,3)+box(12.5,14,9,8,3)))
add('code outline-code-brackets','M8 6L3 11Q2 12 3 13L8 18M16 6L21 11Q22 12 21 13L16 18')
add('code-slash','M7 7L2.5 12L7 17M17 7L21.5 12L17 17M14 3L10 21')
add('code-lines','M7 6L3 10L7 14M13 6L17 10L13 14M4 19H20')
add('pencil-line',pen+'M13 20.5H21')
add('review',smallpane+'M7 9H17M7 15H12M15 15H17')
add('review-active',smallpane+'M7 9H17M7 15L9 17L13 13')
add('branch',ring(6,5.5,2.8)+ring(18,6,2.8)+ring(6,18.5,2.8)+'M6 8.5V15.5M18 9Q18 13.7 12 13.7Q8.7 13.7 7 16')
add('branch-out',ring(5.5,18,2.9)+ring(18,5.5,2.9)+'M5.5 15V3M5.5 14Q5.5 11 10 11H14Q18 11 18 8.5')
add('fork','M12 21V16Q12 14 10 12L4 6M4 11V5H10M12 15L20 5M14 5H20V11')
add('outline-worktree',box(8.5,2,7,6,2.2)+box(2,15.5,7,6,2.2)+box(15,15.5,7,6,2.2)+'M12 8V11.5M5.5 15.5V14Q5.5 11.5 8 11.5H16Q18.5 11.5 18.5 14V15.5')
add('workspace',smallpane+'M3.5 9H20.5M10 9V20')
add('workspace-isolated',smallpane+box(9,9,6,6,2))
add('workspace-new grid-plus',box(3,3,7,7,2.5)+box(14,3,7,7,2.5)+box(3,14,7,7,2.5)+'M14 17.5H21M17.5 14V21')
add('dot-grid',...[5,12,19].flatMap(x=>[5,12,19].map(y=>dot(x,y,1.8))))
add('plugin-drag-grip',...[9,15].flatMap(x=>[5,12,19].map(y=>dot(x,y,1.6))))
add('sidebar layout-left kit-sidebar',pane+'M9 4V20')
add('sidebar-active layout-left-full',pane,solid('M9.8 4H7Q2.5 4 2.5 8V16Q2.5 20 7 20H9.8Z'))
add('layout-left-partial',pane+'M8 8V16')
add('layout-right kit-inspector review-right',pane+'M15 4V20')
add('layout-right-full review-right-full',pane,solid('M14.2 4H17Q21.5 4 21.5 8V16Q21.5 20 17 20H14.2Z'))
add('layout-right-partial',pane+'M16 8V16')
add('layout-bottom',pane+'M3 14H21')
add('layout-bottom-full',pane,solid('M2.5 13.4H21.5V16Q21.5 20 17 20H7Q2.5 20 2.5 16Z'))
add('layout-bottom-partial',pane+'M7 14H17')
add('layout-full',pane)
add('layout-full-tint',pane,solid(box(5.5,7,13,10,2.3)))
add('split review-split',box(2.3,4,8,16,3)+box(13.7,4,8,16,3))
add('unified review-unified',pane+'M7 9H15M7 15H17')
add('window-analytics',pane+'M7 15V12M12 15V8M17 15V10')
add('window-cursor','M9 20H7Q3 20 3 16V8Q3 4 7 4H17Q21 4 21 8V10M3 9H21M12 12L21 15.5L17.2 17.2L15.5 21Z')
add('select-element','M3 8V6Q3 3 6 3H8M16 3H18Q21 3 21 6V8M8 21H6Q3 21 3 18V16M10 10L21.5 14.5L16.5 16.5L14.5 21.5Z')
add('outline-browser-annotate','M9 20H7Q3 20 3 16V8Q3 4 7 4H17Q21 4 21 8M3 9H16M12 21L13 17L19 11L22 14L16 20Z')
add('review-expand-lines timeline-diff-expand-gap oc-narrow-expand-all kit-diff-expand-all kit-diff-line-info-all', 'M8 7L12 3L16 7M12 3V9M8 17L12 21L16 17M12 21V15M3 12H21')
add('review-collapse-lines timeline-diff-collapse-gap','M8 4L12 8L16 4M8 20L12 16L16 20M3 12H21')
add('diff-up kit-diff-expand-up kit-diff-line-info-up','M6 10L12 4L18 10M12 4V15M4 20H20')
add('diff-down kit-diff-expand-down kit-diff-line-info-down','M6 14L12 20L18 14M12 20V9M4 4H20')
add('cloud-upload','M7 18C1 18 1 9 6.5 8.8C8.5 1 19 3 18.4 10C23.3 10.4 23.3 18 17.5 18M12 21V11M8.5 14.5L12 11L15.5 14.5')
add('brain outline-brain','M12 5.5C11.8 1 5.5 2 5.5 6.6C1.6 7.1 1.3 12 4 14C2.4 17.5 5 19.5 7 19.4Q10.3 23.3 12 19Q13.7 23.3 17 19.4C19 19.5 21.6 17.5 20 14C22.7 12 22.4 7.1 18.5 6.6C18.5 2 12.2 1 12 5.5ZM12 5.5V19M8 10Q12 10 12 14M16 13Q12 13 12 17')
add('post-skill kit-sparkle','M11 3Q12 1 13 3L14.4 7.6Q15 9 16.4 9.6L21 11Q23 12 21 13L16.4 14.4Q15 15 14.4 16.4L13 21Q12 23 11 21L9.6 16.4Q9 15 7.6 14.4L3 13Q1 12 3 11L7.6 9.6Q9 9 9.6 7.6Z')
add('mcp','M3.4 12.5L12 3.9C15 .9 19.1 5.1 16.1 8.1L8 16.2M7.8 8.2C11 5 15.2 9 12 12.2L9.4 14.8C6 18.2 10 22.2 13.2 19L20.6 11.6C23.3 8.9 19.6 5 16.5 8.1M13.2 19L15.5 21.3')
add('graduation-cap','M3 9L11 4.5Q12 4 13 4.5L21 9L13 13.5Q12 14 11 13.5ZM6 11V16Q12 22 18 16V11M21 9V16')
add('glasses',ring(6.5,14.5,4.1)+ring(17.5,14.5,4.1)+'M10.6 14.5Q12 12.7 13.4 14.5M2.6 13L5 6H7M21.4 13L19 6H17')
const star='M10.7 3.8Q12 1.6 13.3 3.8L15.4 8L20 8.7Q22.5 9.1 20.6 11.2L17.4 14.5L18.1 19Q18.5 21.7 16 20.3L12 18.1L8 20.3Q5.5 21.7 5.9 19L6.6 14.5L3.4 11.2Q1.5 9.1 4 8.7L8.6 8Z'
add('star kit-star',star)
add('star-filled kit-star-filled',line(star,1.5),solid(star))
add('preset-bolt-filled tiles-bolt-sf-filled-14',solid('M13 2Q16 0 15.2 4L14 10H20Q22 10 20 12L11 22Q8 24 8.8 20L10 14H4Q2 14 4 12Z'))

// Media and secondary controls.
add('photo outline-photo kit-file-image tiles-image-14',smallpane+'M3.5 17L8 12.5Q9.4 11 11 12.5L13.5 15L15.4 13Q17 11.3 18.6 13L21 15.5',dot(14.2,8.4,1.55))
add('outline-video tiles-video-14',box(2.5,5,13.5,14,3.5)+'M16 10L20 7.5Q21.5 6.6 21.5 9V15Q21.5 17.4 20 16.5L16 14')
add('media-play oc-plugin-video-play subagent-started',solid('M6 5.4Q6 1.8 9.4 3.9L20 10.4Q22.6 12 20 13.6L9.4 20.1Q6 22.2 6 18.6Z'))
add('media-pause oc-plugin-video-pause',solid(box(5,4,5.3,16,2)+box(13.7,4,5.3,16,2)))
add('subagent-stopped',ring(),solid(box(8,8,8,8,2.3)))
add('fill-triangle-down kit-triangle-down',solid('M5.5 8H18.5Q20.4 8 19.1 9.7L13.2 16.4Q12 17.9 10.8 16.4L4.9 9.7Q3.6 8 5.5 8Z'))
add('fill-triangle-right kit-triangle-right kit-caret-right oc-fill-triangle-right oc-menu-sub-triangle',solid('M8 5.5Q8 3.6 9.7 4.9L16.4 10.8Q17.9 12 16.4 13.2L9.7 19.1Q8 20.4 8 18.5Z'))
add('waveform outline-wave-audio','M3 10V14M7.5 6V18M12 3V21M16.5 8V16M21 10V14')
const speaker='M6 9H4Q2 9 2 11V13Q2 15 4 15H6L10 19Q12 21 12 18V6Q12 3 10 5Z'
add('media-sound outline-audio oc-plugin-video-sound sidebar-speaker',speaker+'M15.8 9Q18 12 15.8 15M19 5.7Q24 12 19 18.3')
add('media-muted oc-plugin-video-muted sidebar-muted',speaker+'M16 9.5L21 14.5M16 14.5L21 9.5')
add('movie-forward-15',line('M19 3V8H14M19 8A8.8 8.8 0 1 0 20.6 13M8 11L9.5 10V15M16 10H13V12H14.7C17 12 17 15.5 13 15',1.8))
add('movie-back-15',line('M5 3V8H10M5 8A8.8 8.8 0 1 1 3.4 13M8 11L9.5 10V15M16 10H13V12H14.7C17 12 17 15.5 13 15',1.8))
add('jump-chevron-tab','M5 8L12 15L19 8M5 20H19')
add('calendar kit-calendar',box(3,5,18,16,4)+'M8 3V7M16 3V7M3 10H21',dot(8,15),dot(13,15))
add('kit-cursor-text','M8 3Q12 3 12 6V18Q12 21 8 21M16 3Q12 3 12 6M12 18Q12 21 16 21M9 12H15')
add('kit-dialog-resize-grip','M6 20L20 6M14 20L20 14')
add('kit-number-pad-backspace','M20.8 9Q20.8 5 17 5H10Q8 5 6.6 6.8L2.8 11Q2 12 2.8 13L6.6 17.2Q8 19 10 19H17Q20.8 19 20.8 15ZM11 9.5L16 14.5M11 14.5L16 9.5')
add('kit-eyedropper','M15 9L19 5M10 5L19 14M3 21L4 16L12 8L16 12L8 20ZM13 7L17 3Q18.5 1.5 20.5 3.5Q22.5 5.5 21 7L17 11')
add('tiles-antenna-twin-14','M8 7Q3 12 8 17M16 7Q21 12 16 17M5 4Q-2 12 5 20M19 4Q26 12 19 20',dot(12,12,2.3))
add('keycap-initial',smallpane+'M8 8H16M12 8V16M8 16H16')

// Rust constants live in a single TU. The app asks Rune to replace only matching
// presentation glyphs. Roles, accessibility labels, shortcuts and icon ids stay intact.
const header = '// Generated by scripts/bloodcode-round.mjs. Edit the 24-unit paths there.\n'+
  'use rune::Icon;\n\npub(super) fn lookup(icon: &Icon) -> Option<&\'static Icon> {\n    match icon.name {\n'
const cases = shapes.map(({id,ids,body}) => '        '+ids.map(k=>JSON.stringify(k)).join(' | ')+
  ' => Some(&Icon { name: "bc-round-'+id+'", view: 24.0, body: r#"'+body+'"# }),').join('\n')
const rust = header+cases+'\n        _ => None,\n    }\n}\n'
const target = fileURLToPath(new URL('../apps/desktop/src/round_icons.rs',import.meta.url))
if(!fs.existsSync(target)||fs.readFileSync(target,'utf8').replaceAll('\r\n','\n')!==rust)fs.writeFileSync(target,rust)
for (const s of shapes) s.layers = layers(s)
const main = path.resolve(process.argv[1]||'') === fileURLToPath(import.meta.url)
if (main) console.log(shapes.length+' drawings, '+registered.size+' icon ids')
if (main && process.argv[2]) {
  const dir=path.resolve(process.argv[2])
  fs.mkdirSync(path.join(dir,'svg'),{recursive:true})
  const motion = '<style>svg.bc-round{cursor:pointer;touch-action:manipulation;pointer-events:all;overflow:visible}'+
    '@media(prefers-reduced-motion:no-preference){'+
    '.bc-round g{transform-origin:12px 12px;transition:transform 225ms cubic-bezier(.16,1.42,.34,1)}'+
    '.bc-round:active g,button:active .bc-round g,button.tapped .bc-round g{transform:var(--pose);transition:transform 85ms cubic-bezier(.2,.72,.36,1)}'+
    '}</style>'
  const glyph = ({layers}) => '<rect fill="transparent" width="24" height="24"/>'+
    '<g style="--pose:scale(.94)">'+layers.map(({body,x,y,angle,scale})=>
      '<g style="--pose:translate('+x+'px,'+y+'px) rotate('+angle+'deg) scale('+scale+')">'+body+'</g>'
    ).join('')+'</g>'
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" class="bc-round" width="24" height="24" viewBox="0 0 24 24">'
  for(const shape of shapes) {
    fs.writeFileSync(path.join(dir,'svg',shape.id+'.svg'),svg+motion+glyph(shape)+'</svg>\n')
  }
  const page=fs.readFileSync(new URL('./bloodcode-round.html',import.meta.url),'utf8')
  const tiles=shapes.map(shape=>'<button title="'+shape.id+'" data-ids="'+shape.ids.join(' ')+'">'+
    '<svg class="bc-round" aria-hidden="true" viewBox="0 0 24 24">'+glyph(shape)+'</svg><span>'+shape.id+'</span></button>')
  fs.writeFileSync(path.join(dir,'index.html'),page.replace('{{ICONS}}',tiles.join('\n')).replace('{{STYLES}}',motion).replace('{{MOTION}}',JSON.stringify(motion)))
  fs.writeFileSync(path.join(dir,'aliases.json'),JSON.stringify(Object.fromEntries(shapes.flatMap(({id,ids})=>ids.map(k=>[k,id]))),null,2)+'\n')
}
