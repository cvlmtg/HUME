;;; core:git-diff — diff.scm. See docs/pipeline.md.

;;; Paints and records `target` unless `painted` already reads it in `entry`.
(define (git-diff/reconcile-rendering! entry buffer painted set-painted! target paint!)
  (unless (equal? (painted entry) target)
    (paint! buffer target)
    (set-painted! entry target)))

(define (git-diff/signs-visible? entry)
  (git-diff/entry-signs? entry))

(define (git-diff/inline-visible? entry)
  (and (git-diff/entry-inline? entry) (null? (git-diff/entry-covered-by entry))))

;;; The file `buffer` diffs, or #f when it has none or `entry` shows no rendering.
(define (git-diff/diffable-path buffer entry)
  (and entry
       (or (git-diff/signs-visible? entry) (git-diff/inline-visible? entry))
       (buffer-path buffer)))

(define (git-diff/reconcile-signs! entry buffer signs)
  (git-diff/reconcile-rendering! entry buffer git-diff/entry-signs-painted
                                 set-git-diff/entry-signs-painted! signs git-diff/render-signs!))

(define (git-diff/reconcile-inline! entry buffer target)
  (git-diff/reconcile-rendering! entry buffer git-diff/entry-inline-painted
                                 set-git-diff/entry-inline-painted! target
    (lambda (p hunks) (git-diff/render-diff! p git-diff/*source* hunks))))

;;; Paints `hunks` in each visible rendering of `buffer`'s entry and clears each hidden one.
(define (git-diff/apply-hunks! buffer hunks)
  (let ([entry (git-diff/buffer-entry buffer)])
    (git-diff/reconcile-signs! entry buffer
      (if (git-diff/signs-visible? entry) (append-map git-diff/hunk->signs hunks) '()))
    (git-diff/reconcile-inline! entry buffer (if (git-diff/inline-visible? entry) hunks '()))))

;;; Clears each hidden rendering and leaves the visible ones as painted.
(define (git-diff/hide-renderings! pane)
  (let ([entry (git-diff/buffer-entry pane)])
    (unless (git-diff/signs-visible? entry)
      (git-diff/reconcile-signs! entry pane '()))
    (unless (git-diff/inline-visible? entry)
      (git-diff/reconcile-inline! entry pane '()))))

;;; `refresh!`'s `git cat-file` callback — see docs/pipeline.md's "Severity routing".
(define (git-diff/handle-fetch-result! buffer failure-severity result)
  (let ([exit-code (hashmap-ref result 'exit)]
        [stdout (hashmap-ref result 'stdout)])
    (if (equal? exit-code 0)
        (let ([hunks (diff-buffer-lines buffer stdout)])
          (git-diff/entry-set! buffer set-git-diff/entry-ref-text! stdout)
          (git-diff/apply-hunks! buffer hunks))
        (begin
          (log! (if exit-code failure-severity 'error)
                (string-append "git-diff: `git cat-file` failed: "
                               (string-trim-both (hashmap-ref result 'stderr))))
          (git-diff/entry-set! buffer set-git-diff/entry-ref-text! 'unavailable)
          (git-diff/apply-hunks! buffer '())))))

;;; Non-debounced refresh; a buffer without its own ref diffs against `default-ref`.
(define (git-diff/refresh! buffer default-ref failure-severity)
  (let* ([entry (git-diff/buffer-entry buffer)]
         [path (git-diff/diffable-path buffer entry)])
    (when path
      (unless (equal? (git-diff/entry-ref-path entry) path)
        (git-diff/drop-ref-text! buffer))
      (let ([ref-text (git-diff/entry-get buffer git-diff/entry-ref-text)])
        (cond
          [(string? ref-text)
           (git-diff/apply-hunks! buffer (diff-buffer-lines buffer ref-text))]
          [(and (not ref-text) (not (git-diff/slot-job buffer "diff"))
                (git-diff/ensure-trust! buffer path))
           (git-diff/entry-set! buffer set-git-diff/entry-ref-path! path)
           (git-diff/spawn-job! buffer "diff" "git"
                                (list "cat-file" "--filters" "--end-of-options"
                                      (string-append (git-diff/buffer-ref buffer default-ref)
                                                     ":./" (path-file-name path)))
                                (path-parent path)
                                (lambda (result)
                                  (git-diff/handle-fetch-result! buffer failure-severity result)))])))))

;;; Forces a fetch even through a sticky `'unavailable` cache — see docs/pipeline.md.
(define (git-diff/force-refresh! pane default-ref failure-severity)
  (unless (string? (git-diff/entry-get pane git-diff/entry-ref-text))
    (git-diff/entry-set! pane set-git-diff/entry-ref-text! #f))
  (git-diff/refresh! pane default-ref failure-severity))

;;; Drops the cached blob and cancels any fetch in flight without firing its callback.
(define (git-diff/drop-ref-text! buffer)
  (git-diff/cancel-job! buffer "diff")
  (git-diff/entry-set! buffer set-git-diff/entry-ref-text! #f))

;;; Schedules a refetch, first dropping the cached blob and any fetch in flight unless the run is restricted — see docs/architecture.md's "Folder trust".
(define (git-diff/invalidate-ref! pane default-ref)
  (when (trust-code?)
    (git-diff/drop-ref-text! pane))
  (git-diff/schedule-refresh! pane default-ref))

;;; `debounce-by`, keyed per buffer, at 150ms — see docs/pipeline.md.
(define git-diff/schedule-refresh!
  (debounce-by 150 (lambda (buffer default-ref) (git-diff/refresh! buffer default-ref 'trace))
               #:key (lambda (p . _) (pane-buffer p))))
