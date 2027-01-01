;;; core:markdown — paths.scm. See docs/links.md.

;;; Writes a completed path as a destination. See docs/links.md's "Link paths".
(define (md-paths/writer angle? closed?)
  (lambda (path folder?)
    (let* ([wrapped? (or angle? (not (md-destinations/bare? path)))]
           [closes? (and wrapped? (not folder?))])
      (and (or (not wrapped?) (md-destinations/angle-safe? path))
           (cons (string-append (if (and wrapped? (not angle?)) "<" "") path (if closes? ">" ""))
                 (if (and closes? closed?) 1 0))))))

;;; The folders `dir-part` of the destination `typed` may name: one, or none.
(define (md-paths/folders pane typed dir-part)
  (let ([folder (and (not (string-prefix? "/" typed))
                     (not (string-contains typed "#"))
                     (md-destinations/resolve pane dir-part))])
    (if folder (list folder) '())))

;;; Whether the character at `head` is a `>`.
(define (md-paths/before-angle? pane head)
  (equal? ">" (buffer-text pane #:range (hash 'start-char head 'end-char (+ head 1)))))

;;; The `core:paths` site of the destination typed before `head`, or `#f`. See docs/links.md's
;;; "Link paths".
(define (md-paths/site-at pane head)
  (let* ([line-start (line->char-offset pane (char-offset->line pane head))]
         [before (buffer-text pane #:range (hash 'start-char line-start 'end-char head))]
         [opening (string-contains-right before "](")])
    (and opening
         (let* ([after (string-drop before (+ opening 2))]
                [angle? (string-prefix? "<" after)]
                [typed (if angle? (string-drop after 1) after)])
           (and (if angle? (md-destinations/angle-safe? typed) (md-destinations/bare-depth typed))
                (list typed
                      (lambda (dir-part) (md-paths/folders pane typed dir-part))
                      (md-paths/writer angle? (and angle? (md-paths/before-angle? pane head)))))))))
