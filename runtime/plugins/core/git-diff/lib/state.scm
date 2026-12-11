;;; core:git-diff — state.scm. See docs/architecture.md.

;;; Keyed by `(buffer-key pane)`, not `pane` itself — see docs/architecture.md's "State (`state.scm`)".
(define git-diff/*buffers* (box (hash)))

(define-record-type <git-diff/entry>
  (git-diff/entry signs? inline? ref-text ref-path signs-painted inline-painted jobs ref covered-by)
  git-diff/entry?
  (signs? git-diff/entry-signs? set-git-diff/entry-signs!)
  (inline? git-diff/entry-inline? set-git-diff/entry-inline!)
  (ref-text git-diff/entry-ref-text set-git-diff/entry-ref-text!)
  (ref-path git-diff/entry-ref-path set-git-diff/entry-ref-path!)
  (signs-painted git-diff/entry-signs-painted set-git-diff/entry-signs-painted!)
  (inline-painted git-diff/entry-inline-painted set-git-diff/entry-inline-painted!)
  (jobs git-diff/entry-jobs set-git-diff/entry-jobs!)
  (ref git-diff/entry-ref set-git-diff/entry-ref!)
  (covered-by git-diff/entry-covered-by set-git-diff/entry-covered-by!))

;;; SSOT for a buffer's starting shape.
(define (git-diff/fresh-entry signs? inline?)
  (git-diff/entry signs? inline? #f #f '() '() (hash) #f '()))

(define (git-diff/buffer-entry pane)
  (hashmap-ref/default (unbox git-diff/*buffers*) (buffer-key pane) #f))

;;; What `field` reads in `pane`'s entry, or #f when the buffer has no tracked entry.
(define (git-diff/entry-get pane field)
  (let ([entry (git-diff/buffer-entry pane)])
    (and entry (field entry))))

(define (git-diff/put-entry! pane entry)
  (set-box! git-diff/*buffers*
            (hashmap-set (unbox git-diff/*buffers*) (buffer-key pane) entry)))

;;; Cancels the entry's in-flight jobs without firing their callbacks, then drops it.
(define (git-diff/remove-buffer! pane)
  (let ([jobs (git-diff/entry-get pane git-diff/entry-jobs)])
    (when jobs (for-each cancel-async! (hashmap-values jobs))))
  (set-box! git-diff/*buffers* (hashmap-delete (unbox git-diff/*buffers*) (buffer-key pane))))

;;; Raises when `pane`'s buffer has no entry — see docs/architecture.md.
(define (git-diff/entry-set! pane set-field! value)
  (let ([entry (git-diff/buffer-entry pane)])
    (unless entry
      (error "core:git-diff: no state for the buffer to set a field of" set-field!))
    (set-field! entry value)))

;;; Creates `pane`'s entry with these flags when it has none; #t when it did.
(define (git-diff/ensure-entry! pane signs? inline?)
  (and (not (git-diff/buffer-entry pane))
       (begin (git-diff/put-entry! pane (git-diff/fresh-entry signs? inline?)) #t)))

;;; The buffer's own ref, else `default`.
(define (git-diff/buffer-ref pane default)
  (or (git-diff/entry-get pane git-diff/entry-ref) default))

;;; Flips the flag `flag` reads and `set-flag!` writes, and returns the new value.
(define (git-diff/toggle-flag! pane flag set-flag!)
  (let ([new? (not (git-diff/entry-get pane flag))])
    (git-diff/entry-set! pane set-flag! new?)
    new?))

;;; See docs/rendering.md's "Rendering another plugin's hunks".
(define (git-diff/add-cover! pane source)
  (let ([covers (git-diff/entry-get pane git-diff/entry-covered-by)])
    (unless (member source covers)
      (git-diff/entry-set! pane set-git-diff/entry-covered-by! (cons source covers)))))

(define (git-diff/remove-cover! pane source)
  (git-diff/entry-set! pane set-git-diff/entry-covered-by!
                       (delete source (git-diff/entry-get pane git-diff/entry-covered-by))))

;;; The job in slot `key`, or #f.
(define (git-diff/slot-job pane key)
  (let ([jobs (git-diff/entry-get pane git-diff/entry-jobs)])
    (and jobs (hashmap-ref/default jobs key #f))))

;;; Puts `job` in slot `key`, or empties the slot when `job` is #f.
(define (git-diff/set-slot! pane key job)
  (let ([jobs (git-diff/entry-get pane git-diff/entry-jobs)])
    (git-diff/entry-set! pane set-git-diff/entry-jobs!
                         (if job (hashmap-set jobs key job) (hashmap-delete jobs key)))))

;;; Cancels the job in slot `key` without firing its callback — see docs/architecture.md.
(define (git-diff/cancel-job! pane key)
  (let ([job (git-diff/slot-job pane key)])
    (when job
      (cancel-async! job)
      (git-diff/set-slot! pane key #f))))

;;; Starts `program` as the job in slot `key`, cancelling that slot's current
;;; job. `on-result` runs only while the job still owns the slot, so a result
;;; queued before a cancel or a replacement is dropped.
(define (git-diff/spawn-job! pane key program args cwd on-result)
  (git-diff/cancel-job! pane key)
  (let* ([id (box #f)]
         [job (spawn-async! program args
                (lambda (result)
                  (when (equal? (git-diff/slot-job pane key) (unbox id))
                    (git-diff/set-slot! pane key #f)
                    (on-result result)))
                #:cwd cwd)])
    (set-box! id job)
    (git-diff/set-slot! pane key job)))
