;;; core:markdown — inline.scm. See docs/elements.md.

(define (md-preview/hidden start end reveal) (md-preview/conceal start end #f #f reveal))

(define (md-preview/link-text link text reveal)
  (list (md-preview/hidden (md-preview/capture-start link) (md-preview/capture-start text) reveal)
        (md-preview/hidden (md-preview/capture-end text) (md-preview/capture-end link) reveal)))

(define (md-preview/autolink c reveal)
  (let ([start (md-preview/capture-start c)] [end (md-preview/capture-end c)])
    (list (md-preview/hidden start (+ start 1) reveal) (md-preview/hidden (- end 1) end reveal))))

(define (md-preview/escape c reveal)
  (let ([start (md-preview/capture-start c)])
    (list (md-preview/hidden start (+ start 1) reveal))))

(define (md-preview/entity c line-of line-info reveal)
  (let* ([start (md-preview/capture-start c)]
         [end (md-preview/capture-end c)]
         [text (md-preview/entity-text (md-preview/line-slice start end line-of line-info))])
    (if text (list (md-preview/conceal start end text #f reveal)) '())))

;;; `(table-reveal start)` is the reveal of the table holding `start`, or `#f`.
(define (md-preview/inline-elements matches line-of line-info table-reveal)
  (append-map (lambda (run)
                (let* ([c (car run)]
                       [name (car c)]
                       [reveal (table-reveal (md-preview/capture-start c))])
                  (cond
                    [(equal? name "span")
                     (md-preview/hidden-revealing (md-preview/children run)
                                                  (or reveal (md-preview/line-span line-of c)))]
                    [(equal? name "link") (md-preview/link-text c (car (md-preview/children run)) reveal)]
                    [(equal? name "autolink") (md-preview/autolink c reveal)]
                    [(equal? name "escape") (md-preview/escape c reveal)]
                    [(equal? name "entity") (md-preview/entity c line-of line-info reveal)]
                    [else (error (string-append "markdown: unknown inline capture " name))])))
              (md-preview/runs matches)))
