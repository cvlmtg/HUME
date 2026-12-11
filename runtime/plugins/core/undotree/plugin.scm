;;; core:undotree — plugin.scm. See README.md.

(include "render.scm")

;; ── Session ──────────────────────────────────────────────────────────────────
;; See README.md's "Session".

(define-record-type <undotree/session>
  (undotree/session drawer pane drawn timer)
  undotree/session?
  (drawer undotree/session-drawer)
  (pane undotree/session-pane)
  (drawn undotree/session-drawn)
  (timer undotree/session-timer))

(define undotree/*session* #f)

;; ── Revision diff ────────────────────────────────────────────────────────────
;; See README.md's "Revision diff".

(define undotree/*source* "undotree")
(define undotree/diff-command "git-diff/render-diff")
(define undotree/release-command "git-diff/release-diff")

(define (undotree/diff-available?)
  (and (command-exists? undotree/diff-command) (command-exists? undotree/release-command)))

(define (undotree/draw-diff! pane node)
  (let ([parent (hashmap-ref node 'parent)])
    (call! undotree/diff-command pane undotree/*source*
           (if parent (hashmap-ref (buffer-revision-diff pane parent) 'hunks) '()))))

(define (undotree/clear-diff! session)
  (let ([pane (undotree/session-pane session)])
    (when (and (undotree/session-drawn session) (buffer-live? pane))
      (call! undotree/release-command pane undotree/*source*))))

(define (undotree/end-session!)
  (let ([session undotree/*session*])
    (set! undotree/*session* #f)
    (when session
      (cancel-timer! (undotree/session-timer session))
      (undotree/clear-diff! session))))

(define (undotree/session-drawer? drawer)
  (and undotree/*session* (equal? (undotree/session-drawer undotree/*session*) drawer)))

(define (undotree/shows-buffer? session pane)
  (and session (equal? (buffer-key pane) (buffer-key (undotree/session-pane session)))))

;;; Makes `drawer`, which shows `pane`'s freshly rendered tree, the session.
;;; The session is stored before the diff is drawn, so a raising renderer
;;; leaves it matching the drawer.
(define (undotree/commit! drawer pane rendered)
  (let* ([previous undotree/*session*]
         [node (undotree/rendered-current-node rendered)]
         [revision (and (undotree/diff-available?) (hashmap-ref node 'id))]
         [same-buffer? (undotree/shows-buffer? previous pane)]
         [timer (after! (* (undotree/rendered-next-change-secs rendered) 1000)
                        (lambda ()
                          (when (undotree/session-drawer? drawer)
                            (undotree/show!))))])
    (set! undotree/*session*
          (undotree/session drawer pane revision timer))
    (when previous
      (cancel-timer! (undotree/session-timer previous)))
    (when (and previous (not same-buffer?))
      (undotree/clear-diff! previous))
    (when (and revision
               (not (and same-buffer? (equal? revision (undotree/session-drawn previous)))))
      (undotree/draw-diff! pane node))))

;; ── Drawer ───────────────────────────────────────────────────────────────────

(define (undotree/on-select node drawer)
  (when (undotree/session-drawer? drawer)
    (if node
        (undotree/jump! node)
        (undotree/end-session!))))

;;; Re-renders the focused pane's tree into the open drawer. See README.md's "Refresh".
(define (undotree/show!)
  (let* ([session undotree/*session*]
         [pane (focused-pane)]
         [drawer (undotree/session-drawer session)]
         [selection (drawer-selection drawer)])
    (if (not selection)
        (undotree/end-session!)
        (let* ([rendered (undotree/render (buffer-undo-tree pane))]
               [kept (and (undotree/shows-buffer? session pane)
                          ((undotree/rendered-row-of rendered) (hashmap-ref (car selection) 'id)))]
               [highlight (or kept (undotree/rendered-current rendered))])
          (if (update-drawer-list! drawer (undotree/rendered-nodes rendered) undotree/on-select highlight
                                   #:render (undotree/rendered-render rendered))
              (undotree/commit! drawer pane rendered)
              (undotree/end-session!))))))

(define (undotree/jump! node)
  (let ([pane (focused-pane)])
    (if (undotree/shows-buffer? undotree/*session* pane)
        (goto-revision! pane (hashmap-ref node 'id))
        (undotree/show!))))

(define (undotree/open! pane)
  (undotree/end-session!)
  (let* ([rendered (undotree/render (buffer-undo-tree pane))]
         [drawer (show-drawer-list! (focused-pane) (undotree/rendered-nodes rendered)
                                    undotree/on-select
                                    #:selected (undotree/rendered-current rendered)
                                    #:render (undotree/rendered-render rendered))])
    (when drawer
      (undotree/commit! drawer pane rendered)
      (unless (undotree/diff-available?)
        (log! 'info "undotree: load core:git-diff to see what each revision changed")))))

(define (undotree/toggle! pane)
  (let ([session undotree/*session*])
    (if (and session (drawer-selection (undotree/session-drawer session)))
        (begin
          (close-drawer! (undotree/session-drawer session))
          (undotree/end-session!))
        (undotree/open! pane))))

;; ── Commands ─────────────────────────────────────────────────────────────────

(define undotree/toggle-doc
  "Show or hide the focused buffer's undo tree in the bottom drawer. Enter on a row jumps to that revision.")

(define-command! "undotree/toggle" undotree/toggle-doc undotree/toggle!)

(define-typed-command! "undotree" undotree/toggle-doc undotree/toggle!)

;; ── Hooks ────────────────────────────────────────────────────────────────────

(register-hook! 'on-undo-history-changed
  (lambda (pane)
    (when (undotree/shows-buffer? undotree/*session* pane)
      (undotree/show!))))

(register-hook! 'on-buffer-enter
  (lambda (pane)
    (when undotree/*session*
      (undotree/show!))))
