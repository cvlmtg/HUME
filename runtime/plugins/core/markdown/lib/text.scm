;;; core:markdown — text.scm. See docs/architecture.md.

(define (md-preview/text-lines text)
  (let loop ([parts (string-split text "\n")] [start 0] [lines '()])
    (if (or (null? parts) (null? (cdr parts)))
        (list->vector (reverse lines))
        (loop (cdr parts) (+ start (string-length (car parts)) 1)
              (cons (cons start (car parts)) lines)))))

(define (md-preview/text-line-of lines)
  (lambda (char)
    (let loop ([low 0] [high (vector-length lines)])
      (if (< (+ low 1) high)
          (let ([mid (quotient (+ low high) 2)])
            (if (<= (car (vector-ref lines mid)) char)
                (loop mid high)
                (loop low mid)))
          low))))

(define (md-preview/format-text text parsed rule-width)
  (let* ([lines (md-preview/text-lines text)]
         [line-count (vector-length lines)]
         [found (md-preview/elements
                  (parsed-text-captures parsed "markdown" md-preview/block-query)
                  (lambda (ranges)
                    (parsed-text-captures parsed "markdown.inline" md-preview/inline-query))
                  (list (hashmap (make-default-comparator) 'start-line 0 'end-line line-count))
                  (md-preview/text-line-of lines)
                  (lambda (line) (vector-ref lines line))
                  line-count
                  rule-width)])
    (hashmap (make-default-comparator)
             'conceals (hashmap-ref found 'conceals)
             'overlaps 'drop
             'line-backgrounds (hashmap-ref found 'bands)
             'highlights (hashmap-ref found 'highlights))))
